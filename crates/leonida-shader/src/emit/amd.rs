//! Workarounds for AMD's D3D12 shader compiler (`amdxc64.dll`), from PastiiJay/klbf-lab. Each
//! is behind a switch of its own, off unless set to `1`, and only the opt-in `amd` profile of
//! `gpu-profiles.json` sets them: none was measured on an AMD card here. Every switch is part of
//! the translation: the shader cache keys on them (`leonida-gpu`'s `shader_cache::KEYED`).

use super::*;

/// One workaround, for [`on`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fix {
    /// `LEONIDA_ANNOTATE_LOCAL`: an `annotateHandle` is reused within its block only
    /// (`bitcode::opt`). Reused across blocks, AMD's compiler ends the process with an access
    /// violation on compute programs that use a heap handle in several blocks (klbf-lab
    /// 556982b, mynzjerko).
    AnnotateLocal,
    /// `LEONIDA_SIZE_HANDLE`: a buffer's size read from its descriptor is asked through a heap
    /// handle of its own, marked non-uniform ([`Lower::size_handle`]; klbf-lab 366be7e,
    /// fxceless/victory-fork #1213).
    SizeHandle,
    /// `LEONIDA_I64_SPLIT`: 64-bit integer compares on their two dwords
    /// ([`Lower::cmp64_dwords`]; klbf-lab 0e3a52c, upstream VIctory #1599).
    I64Split,
    /// `LEONIDA_NAN_GUARD`: colour exports and typed stores lose NaNs and infinities
    /// ([`Lower::nan_guard`]; klbf-lab 038c455).
    NanGuard,
}

impl Fix {
    const ALL: [Fix; 4] = [Fix::AnnotateLocal, Fix::SizeHandle, Fix::I64Split, Fix::NanGuard];

    fn switch(self) -> &'static str {
        match self {
            Fix::AnnotateLocal => "LEONIDA_ANNOTATE_LOCAL",
            Fix::SizeHandle => "LEONIDA_SIZE_HANDLE",
            Fix::I64Split => "LEONIDA_I64_SPLIT",
            Fix::NanGuard => "LEONIDA_NAN_GUARD",
        }
    }

    fn bit(self) -> u8 {
        1 << self as u8
    }
}

#[cfg(test)]
thread_local! {
    /// [`on`] for the tests of one thread: the bits of the fixes that are on.
    static FOR_TESTS: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
}

/// Whether `fix` is on: its switch is `1`.
pub(crate) fn on(fix: Fix) -> bool {
    #[cfg(test)]
    if let Some(bits) = FOR_TESTS.with(std::cell::Cell::get) {
        return bits & fix.bit() != 0;
    }
    static BITS: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    let bits = *BITS.get_or_init(|| bits_of(|name| std::env::var_os(name)));
    bits & fix.bit() != 0
}

/// The bits of the fixes whose switch `get` gives as `1`. Pure, for testing.
fn bits_of(get: impl Fn(&str) -> Option<std::ffi::OsString>) -> u8 {
    Fix::ALL
        .iter()
        .filter(|f| get(f.switch()).is_some_and(|v| v == "1"))
        .fold(0, |bits, f| bits | f.bit())
}

/// Runs `f` on this thread with exactly `fixes` on, whatever the switches say.
#[cfg(test)]
pub(crate) fn with_fixes<T>(fixes: &[Fix], f: impl FnOnce() -> T) -> T {
    let bits = fixes.iter().fold(0, |bits, f| bits | f.bit());
    let old = FOR_TESTS.with(|c| c.replace(Some(bits)));
    let out = f();
    FOR_TESTS.with(|c| c.set(old));
    out
}

impl Lower<'_> {
    /// [`Fix::SizeHandle`]: the handle a buffer's size is asked through, one of its own marked
    /// non-uniform. AMD's compiler (RX 9070 XT, driver 32.0.32029.2010) reads a null pointer
    /// compiling the query through the uniform heap handle the buffer's loads use, and the
    /// process ends: five of the title's compute programs (tree skinning and animation, skinned
    /// particles, a ped material's ray resolve) did so in klbf-lab.
    pub(super) fn size_handle(
        &mut self,
        site: Site,
        first: u8,
        src: &Source,
        props: (u32, u32),
    ) -> Result<V, Why> {
        let index = self.heap_index(site, first, false)?;
        // (the same view the loads read: a raw twin's index when they read one)
        let (index, bounded) = self.raw_twin(src, index, false, props);
        Ok(self.s.size_handle(self.cur, index, props, bounded))
    }

    /// Operand `k` of a 64-bit instruction as its low and high dwords (i32), as
    /// [`Self::src64`] reads it: register pairs, inline constants and the literals of signed
    /// operands sign-extended, other literals and the null register zero-extended.
    fn src64_dwords(&mut self, inst: &Inst, k: usize) -> Result<(V, V), Why> {
        let Fields::Valu(v) = &inst.fields else {
            unreachable!()
        };
        if v.abs >> k & 1 != 0 || v.neg >> k & 1 != 0 || v.sdwa.is_some() || v.dpp.is_some() {
            return Err("64-bit operand modifiers");
        }
        let op = *v.src.get(k).ok_or("a missing operand")?;
        let pair = |l: &mut Self, r: Reg, r1: Reg| -> Result<(V, V), Why> {
            let lo = l.i32_of(inst.read(r).ok_or("an unread operand")?)?;
            let hi = l.i32_of(inst.read(r1).ok_or("an unread operand")?)?;
            Ok((lo, hi))
        };
        let extended = |l: &mut Self, x: u32| {
            let hi = if (x as i32) < 0 { u32::MAX } else { 0 };
            (l.s.m.i32(x), l.s.m.i32(hi))
        };
        match op {
            Operand::Vector { reg, .. } => pair(self, Reg::V(reg), Reg::V(reg + 1)),
            Operand::Scalar { code, .. } if code != NULL => {
                pair(self, Reg::S(code), Reg::S(code + 1))
            }
            Operand::Const(k @ 128..=208) => {
                let x = crate::resource::inline(k).ok_or("a special operand")?;
                Ok(extended(self, x))
            }
            Operand::Literal(x) if inst.name().ends_with("_i64") => Ok(extended(self, x)),
            _ => {
                let x = self.operand(inst, &op)?;
                Ok((x, self.s.m.i32(0)))
            }
        }
    }

    /// [`Fix::I64Split`]: a 64-bit integer compare `op` on the two dwords of its operands, not
    /// as i64. AMD's compiler orders 64-bit integers as if their dwords were swapped (RX 9070
    /// and gfx1036 alike; equality is unaffected), where WARP compares them right. The high
    /// dwords decide, signed when `signed`; equal ones leave it to the low dwords, unsigned.
    pub(super) fn cmp64_dwords(&mut self, inst: &Inst, op: &str, signed: bool) -> Result<V, Why> {
        let c = self.cur;
        let (alo, ahi) = self.src64_dwords(inst, 0)?;
        let (blo, bhi) = self.src64_dwords(inst, 1)?;
        let cmp = |l: &mut Self, p, x, y| l.s.m.cmp(c, p, x, y);
        Ok(match op {
            "eq" | "ne" | "lg" => {
                let lo = cmp(self, pred::EQ, alo, blo);
                let hi = cmp(self, pred::EQ, ahi, bhi);
                let eq = self.s.m.bin(c, Bin::And, lo, hi);
                if op == "eq" {
                    eq
                } else {
                    let yes = self.s.m.bool(true);
                    self.s.m.bin(c, Bin::Xor, eq, yes)
                }
            }
            "lt" | "le" | "gt" | "ge" => {
                let (hi_p, lo_p) = match (op, signed) {
                    ("lt", true) => (pred::SLT, pred::IULT),
                    ("le", true) => (pred::SLT, pred::IULE),
                    ("gt", true) => (pred::SGT, pred::IUGT),
                    ("ge", true) => (pred::SGT, pred::IUGE),
                    ("lt", false) => (pred::IULT, pred::IULT),
                    ("le", false) => (pred::IULT, pred::IULE),
                    ("gt", false) => (pred::IUGT, pred::IUGT),
                    _ => (pred::IUGT, pred::IUGE),
                };
                let hi = cmp(self, hi_p, ahi, bhi);
                let hi_eq = cmp(self, pred::EQ, ahi, bhi);
                let lo = cmp(self, lo_p, alo, blo);
                let lo = self.s.m.bin(c, Bin::And, hi_eq, lo);
                self.s.m.bin(c, Bin::Or, hi, lo)
            }
            _ => return Err("a 64-bit compare"),
        })
    }

    /// [`Fix::NanGuard`]: float `f` that a pixel program exports to a colour target, or a store
    /// writes to a typed image or buffer, with NaN made 0 and an infinity +-65504, so one bad
    /// pixel does not stay in a history the title blends into each frame (purple blocks on AMD
    /// in klbf-lab). `strict` (float targets): every NaN. Otherwise only the NaN the GPU makes
    /// (0x7FC00000, either sign) and infinities: a typed store may carry an integer's bits, and
    /// all-ones or other NaN patterns are common integers. `f` as it is when the fix is off.
    // shortcut: raw buffer stores are left as they are (no type to go by).
    pub(super) fn nan_guard(&mut self, f: V, strict: bool) -> V {
        if !on(Fix::NanGuard) {
            return f;
        }
        let c = self.cur;
        let bits = self.as_int(f);
        let mag = self.s.m.i32(0x7FFF_FFFF);
        let abs = self.s.m.bin(c, Bin::And, bits, mag);
        let inf_bits = self.s.m.i32(0x7F80_0000);
        let nan = if strict {
            self.s.m.cmp(c, pred::IUGT, abs, inf_bits)
        } else {
            let quiet = self.s.m.i32(0x7FC0_0000);
            self.s.m.cmp(c, pred::EQ, abs, quiet)
        };
        let inf = self.s.m.cmp(c, pred::EQ, abs, inf_bits);
        let sign_bit = self.s.m.i32(0x8000_0000);
        let sign = self.s.m.bin(c, Bin::And, bits, sign_bit);
        let big = self.s.m.i32(65504f32.to_bits());
        let big = self.s.m.bin(c, Bin::Or, sign, big);
        let zero = self.s.m.i32(0);
        let r = self.s.m.select(c, inf, big, bits);
        let r = self.s.m.select(c, nan, zero, r);
        self.as_float(r)
    }
}

#[cfg(test)]
mod tests {
    use super::{Fix, bits_of};

    #[test]
    fn every_fix_is_off_unless_its_switch_is_one() {
        assert_eq!(bits_of(|_| None), 0);
        for value in ["0", "true", "on", ""] {
            assert_eq!(bits_of(|_| Some(value.into())), 0, "{value:?}");
        }
        for fix in Fix::ALL {
            let bits = bits_of(|name| (name == fix.switch()).then(|| "1".into()));
            assert_eq!(bits, fix.bit(), "{fix:?}");
        }
    }

    /// (`leonida-gpu` keys on its own list; its tests check these names are in it.)
    #[test]
    fn every_switch_is_part_of_the_translation_fingerprint() {
        let keyed: Vec<&str> = env!("LEONIDA_SHADER_SWITCHES").split(',').collect();
        for fix in Fix::ALL {
            assert!(keyed.contains(&fix.switch()), "{} is not keyed", fix.switch());
        }
    }
}
