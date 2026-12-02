//! Console wave32 pixel and vertex programs on a host that may run them in waves of 64 (AMD),
//! whose wave size a pixel or vertex program cannot declare. With `LEONIDA_PS_HALVES=1` each
//! 32-lane half of a host wave is taken as a console wave of its own: ballots, lane numbers from
//! masks, `v_mbcnt`, first-lane and computed lane reads, whole-wave reductions and sum prefixes
//! are per half. Without it the upper half saw the lower half's mask (a scalarized loop left
//! early, a test of "no lane" true). Nothing changes on a host of 32-lane waves. Off by
//! default: only the opt-in `amd` profile sets it, and it was not measured on an AMD card here.
//! From PastiiJay/klbf-lab 8b0bed5 and d0127a8, where it is on unless `0`.

use super::*;

/// The widest wave the host may run pixel and vertex programs in; see [`set_host_pixel_wave`].
static HOST_PIXEL_WAVE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The host GPU's `WaveLaneCountMax` for pixel and vertex programs: over 32, console wave32
/// programs there are lowered per half wave when `LEONIDA_PS_HALVES=1`. Part of the cache key
/// ([`host_settings`]).
pub fn set_host_pixel_wave(lanes: u32) {
    HOST_PIXEL_WAVE.store(lanes, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
thread_local! {
    /// A test's host pixel wave and switch, for its thread only.
    static TEST_HALVES: std::cell::Cell<Option<(u32, bool)>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` on this thread as on a host of pixel waves of `lanes`, with `LEONIDA_PS_HALVES` `on`.
#[cfg(test)]
pub(crate) fn with_pixel_wave<R>(lanes: u32, on: bool, f: impl FnOnce() -> R) -> R {
    let was = TEST_HALVES.replace(Some((lanes, on)));
    let r = f();
    TEST_HALVES.set(was);
    r
}

pub(crate) fn host_pixel_wave() -> u32 {
    #[cfg(test)]
    if let Some((lanes, _)) = TEST_HALVES.get() {
        return lanes;
    }
    HOST_PIXEL_WAVE.load(std::sync::atomic::Ordering::Relaxed)
}

fn ps_halves_on() -> bool {
    #[cfg(test)]
    if let Some((_, on)) = TEST_HALVES.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LEONIDA_PS_HALVES").is_some_and(|v| v == "1"))
}

/// Whether `native` is lowered per half wave ([`Lower::half_waves`]).
pub(super) fn half_waves(native: &NativeProgram) -> bool {
    matches!(native.stage, HwStage::Ps | HwStage::Vs)
        && !native.wave64
        && host_pixel_wave() > 32
        && ps_halves_on()
}

impl Lower<'_> {
    /// Of a host ballot's dwords `lo`, `hi`, the one of this lane's half.
    pub(super) fn half_word(&mut self, at: usize, lo: V, hi: V) -> V {
        let lane = self.s.op(at, "waveGetLaneIndex", Attr::ReadOnly, self.s.t.i32, 111, &[]);
        let k32 = self.s.m.i32(32);
        let low = self.s.m.cmp(at, pred::IULT, lane, k32);
        self.s.m.select(at, low, lo, hi)
    }

    /// Host lane 0 of this lane's half (0 or 32).
    pub(super) fn half_base(&mut self, at: usize) -> V {
        let lane = self.s.op(at, "waveGetLaneIndex", Attr::ReadOnly, self.s.t.i32, 111, &[]);
        let k32 = self.s.m.i32(32);
        self.s.m.bin(at, Bin::And, lane, k32)
    }

    /// A whole-wave reduction (or sum prefix, `prefix`: inclusive) of `arg` per half wave: two
    /// host reductions, the other half giving the identity `id` (a prefix only needs the lower
    /// half left out of the upper half's).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn half_reduce(
        &mut self,
        c: usize,
        op: crate::emit::wave::Op,
        prefix: Option<bool>,
        arg: V,
        id: V,
        float: bool,
        ty: crate::emit::bitcode::Ty,
        sfx: &str,
    ) -> Result<V, Why> {
        let i32t = self.s.t.i32;
        let lane = self.s.op(c, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[]);
        let k32 = self.s.m.i32(32);
        let upper = self.s.m.cmp(c, pred::IUGE, lane, k32);
        let idv = if float { self.as_float(id) } else { id };
        let up_arg = self.s.m.select(c, upper, arg, idv);
        let r_up = self.wave_reduce(c, op, prefix, up_arg, ty, sfx)?;
        let lo_arg = if prefix.is_some() { arg } else { self.s.m.select(c, upper, idv, arg) };
        let r_lo = self.wave_reduce(c, op, prefix, lo_arg, ty, sfx)?;
        Ok(self.s.m.select(c, upper, r_up, r_lo))
    }

    /// A whole-wave reduction (or sum prefix, `prefix`: inclusive) of `arg` over the host wave.
    pub(super) fn wave_reduce(
        &mut self,
        c: usize,
        op: crate::emit::wave::Op,
        prefix: Option<bool>,
        arg: V,
        ty: crate::emit::bitcode::Ty,
        sfx: &str,
    ) -> Result<V, Why> {
        use crate::emit::wave::Op;
        let i32t = self.s.t.i32;
        Ok(match (op, prefix) {
            (Op::AddU | Op::AddF, Some(inclusive)) => {
                let (k0, k1) = (self.s.m.i8(0), self.s.m.i8(1));
                let r = self.s.op(
                    c,
                    &format!("wavePrefixOp.{sfx}"),
                    Attr::NoUnwind,
                    ty,
                    121,
                    &[arg, k0, k1],
                );
                if inclusive {
                    self.s.m.bin(c, Bin::Add, r, arg)
                } else {
                    r
                }
            }
            (_, Some(_)) => return Err("a wave prefix of an operation other than a sum"),
            (Op::Or | Op::And | Op::Xor, None) => {
                let k = self.s.m.i8(match op {
                    Op::And => 0,
                    Op::Or => 1,
                    _ => 2,
                });
                self.s
                    .op(c, "waveActiveBit.i32", Attr::NoUnwind, i32t, 120, &[arg, k])
            }
            (_, None) => {
                let (code, unsigned) = match op {
                    Op::AddU => (0, 1),
                    Op::AddF => (0, 0),
                    Op::MinU => (2, 1),
                    Op::MaxU => (3, 1),
                    Op::MinI | Op::MinF => (2, 0),
                    _ => (3, 0),
                };
                let (k, u) = (self.s.m.i8(code), self.s.m.i8(unsigned));
                self.s.op(
                    c,
                    &format!("waveActiveOp.{sfx}"),
                    Attr::NoUnwind,
                    ty,
                    119,
                    &[arg, k, u],
                )
            }
        })
    }
}
