//! Dual-lane `wave64` compute lowering for 32-lane hosts (NVIDIA).
//!
//! A console `wave64` compute shader whose thread group holds several 64-lane
//! console waves (`threads = [64*k, 1, 1]`, `k >= 2`) previously split each
//! console wave across two separate 32-lane host warps that synchronized
//! through an LDS atomic counter spin-loop (`Lower::meet`) on every
//! cross-lane operation and ordered LDS access.
//!
//! Instead, when eligible (`LEONIDA_DUAL_LANE_WAVE64`, on by default), this
//! module halves the host thread group (`[32*k, 1, 1]`) so **one 32-lane host
//! warp executes one full 64-lane console wave**: each host thread `h` holds
//! console lane `lo = (h >> 5) * 64 + (h & 31)` and `hi = lo + 32`. Scalar
//! registers (including the explicit 64-bit `EXEC` and `VCC` masks and `SCC`)
//! stay single and warp-uniform, every CFG branch stays warp-uniform, and all
//! cross-lane operations (`v_readfirstlane`, `v_readlane`, `v_cmp`/`v_cmpx`,
//! `v_mbcnt`, `s_bcnt1_i32_b64`, `s_and_saveexec_b64`) lower directly to
//! register + warp intrinsics with zero LDS exchange and zero spin-loops.

use std::collections::HashMap;

use super::*;
use crate::ir::{M0, VCC};

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_DUAL_LANE: std::cell::Cell<Option<bool>> = const {
        std::cell::Cell::new(None)
    };
}

thread_local! {
    /// Active while `emit::emit` tries dual-lane `wave64` lowering on the
    /// unmodified IR program (before `without_skips` / `without_early_outs`
    /// strip `s_cbranch_execz` branches).
    pub(super) static TRY_DUAL_LANE: std::cell::Cell<bool> = const {
        std::cell::Cell::new(false)
    };
}

/// Runs `f` with dual-lane `wave64` lowering active in [`lower_options`].
pub(in crate::emit) fn with_dual_lane<T>(f: impl FnOnce() -> T) -> T {
    let was = TRY_DUAL_LANE.replace(true);
    let r = f();
    TRY_DUAL_LANE.set(was);
    r
}

/// Whether dual-lane `wave64` lowering is enabled (`LEONIDA_DUAL_LANE_WAVE64=0`
/// falls back to split-wave `PAIR_MEETINGS`).
pub(in crate::emit) fn enabled() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_DUAL_LANE.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LEONIDA_DUAL_LANE_WAVE64").is_none_or(|v| v != "0"))
}

/// Attempts to lower a multi-wave console `wave64` compute shader in dual-lane
/// mode (one host `wave32` per console `wave64`). Returns `Ok(None)` when the
/// program is ineligible or uses an instruction/binding not handled here so
/// callers fall back cleanly to split-wave `Lower`.
pub(super) fn try_lower(parts: &Parts, guards: bool) -> Result<Option<Lowered>, ShaderError> {
    if !enabled() || !parts.native.wave64 || host_max_wave() != 32 {
        return Ok(None);
    }
    let StageIo::Cs(cs) = parts.native.io else {
        return Ok(None);
    };
    if cs.threads[0] < 128
        || !cs.threads[0].is_multiple_of(64)
        || cs.threads[1] != 1
        || cs.threads[2] != 1
    {
        return Ok(None);
    }
    // Keep worst-case 2x VGPR footprint well below the 255-VGPR hardware cap.
    if parts.p.vgprs > 64 {
        return Ok(None);
    }
    if parts.p.blocks.iter().any(|b| matches!(b.exit, Exit::Indirect)) {
        return Ok(None);
    }
    let bad = HashMap::new();
    let dual = DualLower::new(parts, &bad, cs.threads, guards);
    match dual.run() {
        Ok(lowered) => Ok(Some(lowered)),
        Err(why) => {
            if std::env::var_os("LEONIDA_WAVE_WHY").is_some() {
                eprintln!("DUAL-LANE fallback: {why}");
            }
            Ok(None)
        }
    }
}

struct DualLower<'a> {
    l: Lower<'a>,
    /// Per-VGPR SSA value: `(lo_lane_i32, hi_lane_i32)`.
    vvals: HashMap<Value, (V, V)>,
    /// `1u32 << host_lane`, computed once in entry.
    lane_bit: V,
    /// `(1u32 << host_lane) - 1u32`, computed once in entry (for `v_mbcnt`).
    lane_lo_mask: V,
    /// Console linear thread id for `(lo, hi)` halves, computed once in entry.
    tid: (V, V),
    /// DXIL entry block index for each IR block `0..p.blocks.len()`.
    dx_block: Vec<usize>,
    /// Final DXIL block index after lowering each IR block (for PHI edges).
    tail_block: Vec<Option<usize>>,
    /// Deferred PHI wirings: `(dx_phi, ir_block_idx, phi_idx, is_hi_half)`.
    pending_phis: Vec<(V, usize, usize, Option<bool>)>,
    /// Coherent UAV entries (those accessed with `glc` / atomics).
    coherent_ready: bool,
}

impl<'a> DualLower<'a> {
    fn new(parts: &'a Parts<'a>, bad: &'a HashMap<Value, Why>, cs_threads: [u32; 3], guards: bool) -> Self {
        let mut l = Lower::new(parts, bad);
        // Override split-wave state with pure dual-lane host wave32 state.
        l.s.threads = Some([cs_threads[0] / 2, cs_threads[1], cs_threads[2]]);
        l.s.lds_dwords = l.s.title_lds_dwords;
        l.s.wave_size = Some(32);
        l.s.flags |= flags::WAVE_OPS;
        l.exchange = None;
        l.halves = None;
        l.pairs = None;
        l.split_lds = false;
        l.lds_meet = None;
        l.ticket = None;
        l.local = false;
        l.mask_ok = false;
        l.buffer_load_guards = guards;

        let e = l.s.entry;
        let i32t = l.s.t.i32;
        let host_tid = l.s.op(e, "flattenedThreadIdInGroup.i32", Attr::ReadNone, i32t, 96, &[]);
        let host_lane = l.s.op(e, "waveGetLaneIndex", Attr::ReadNone, i32t, 111, &[]);
        let one = l.s.m.i32(1);
        let lane_bit = l.s.m.bin(e, Bin::Shl, one, host_lane);
        let lane_lo_mask = l.s.m.bin(e, Bin::Sub, lane_bit, one);
        // Console wave index = host_tid >> 5 (for 1D `[32*k, 1, 1]`, each
        // 32-lane host warp holds one contiguous 32-thread slice).
        let five = l.s.m.i32(5);
        let six = l.s.m.i32(6);
        let k32 = l.s.m.i32(32);
        let wave_id = l.s.m.bin(e, Bin::LShr, host_tid, five);
        let wave_base = l.s.m.bin(e, Bin::Shl, wave_id, six);
        let tid_lo = l.s.m.bin(e, Bin::Or, wave_base, host_lane);
        let tid_hi = l.s.m.bin(e, Bin::Add, tid_lo, k32);

        let n = parts.p.blocks.len();
        let dx_block = (0..n).map(|_| l.s.m.new_block()).collect();
        DualLower {
            l,
            vvals: HashMap::new(),
            lane_bit,
            lane_lo_mask,
            tid: (tid_lo, tid_hi),
            dx_block,
            tail_block: vec![None; n],
            pending_phis: Vec::new(),
            coherent_ready: false,
        }
    }

    fn run(mut self) -> Result<Lowered, Why> {
        self.mark_coherent();
        self.init_inputs()?;
        self.create_phis()?;

        let order = crate::ir::reverse_postorder(&self.l.x.p.blocks);
        let mut reachable = vec![false; self.l.x.p.blocks.len()];
        for &b in &order {
            reachable[b] = true;
        }
        // Entry jumps directly to block 0.
        let entry = self.l.s.entry;
        self.l.s.m.terminate(entry, Term::Br(self.dx_block[0]));

        for &b in &order {
            self.lower_block(b)?;
        }

        // Any unreachable blocks get a trivial `ret void` so bitcode stays valid.
        for (b, &reach) in reachable.iter().enumerate() {
            if !reach {
                self.l.s.m.terminate(self.dx_block[b], Term::Ret);
            }
        }

        // Wire PHI incoming values from all reachable predecessors.
        let pending = std::mem::take(&mut self.pending_phis);
        for (dx_phi, b, pi, half) in pending {
            if !reachable[b] {
                continue;
            }
            let block = &self.l.x.p.blocks[b];
            let phi = &block.phis[pi];
            let mut incoming = Vec::with_capacity(block.preds.len());
            for (&pred_b, &arg) in block.preds.iter().zip(&phi.args) {
                let Some(pred_tail) = self.tail_block[pred_b] else {
                    continue;
                };
                let val = match half {
                    Some(is_hi) => {
                        let (lo, hi) = self.vval(arg)?;
                        if is_hi { hi } else { lo }
                    }
                    None => match phi.reg {
                        Reg::Scc => self.scc_val(arg)?,
                        Reg::S(_) => self.sval(arg)?,
                        Reg::V(_) => unreachable!(),
                    },
                };
                incoming.push((val, pred_tail));
            }
            self.l.s.m.set_phi(dx_phi, incoming);
        }

        let user_data = self.l.user_reads.values().copied().collect();
        self.l.s.samplers = self.l.samplers.len() as u32;
        let root_cbvs = self.l.s.root_cbvs.iter().map(|r| r.0).collect();
        let root_srvs = self.l.s.root_srvs.iter().map(|r| r.0).collect();
        let root_uavs = self.l.s.root_uavs.iter().map(|r| r.0).collect();
        let cmp_samplers = self.l.s.cmp_samplers;
        let wave_size = self.l.s.wave_size;
        Ok(Lowered {
            wave_size,
            cmp_samplers,
            root_cbvs,
            root_srvs,
            root_uavs,
            #[cfg(test)]
            nonuniform_handles: self.l.s.nonuniform_handles,
            #[cfg(test)]
            wave_ops: self.l.s.flags & flags::WAVE_OPS != 0,
            #[cfg(test)]
            early_depth: self.l.s.flags & flags::EARLY_DEPTH_STENCIL != 0,
            #[cfg(test)]
            loop_caps: Vec::new(),
            dxil: self.l.s.finish(),
            user_data,
            image_bindings: self.l.image_bindings,
            samplers: self.l.samplers,
        })
    }

    fn mark_coherent(&mut self) {
        if self.coherent_ready {
            return;
        }
        self.coherent_ready = true;
        let mut found = Vec::new();
        for (b, block) in self.l.x.p.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                let glc = match &inst.fields {
                    Fields::Buffer { cache, .. } => cache.glc || inst.name().contains("atomic"),
                    _ => false,
                };
                if glc
                    && let Some(&src) = self.l.descriptors.get(&((b, i), false))
                    && let Some(entry) = self.l.entry(src)
                {
                    found.push(entry);
                }
            }
        }
        self.l.coherent.extend(found);
    }

    fn init_inputs(&mut self) -> Result<(), Why> {
        let io_inputs: HashMap<Value, Input> = self.l.x.io.inputs.iter().copied().collect();
        let all_ones = self.l.s.m.i32(u32::MAX);
        let zero = self.l.s.m.i32(0);
        let i32t = self.l.s.t.i32;
        for &(reg, v) in &self.l.x.p.inputs {
            match reg {
                Reg::S(_) if self.l.params.contains_key(&v) => continue,
                Reg::S(c) if c == EXEC || c == EXEC + 1 => {
                    self.l.vals.insert(v, Val::I32(all_ones));
                }
                Reg::S(n) => {
                    let val = match io_inputs.get(&v) {
                        Some(&Input::GroupId(axis)) => {
                            let a = self.l.s.m.i32(u32::from(axis));
                            let g = self.l.s.op(self.l.s.entry, "groupId.i32", Attr::ReadNone, i32t, 94, &[a]);
                            Val::I32(g)
                        }
                        Some(_) => return Err("unsupported compute SGPR input in dual_lane"),
                        None if n == VCC || n == VCC + 1 || n == M0 || n >= crate::ir::PARKED => Val::I32(zero),
                        None if n <= 105 && self.l.x.io.initialized_sgprs.is_some_and(|k| n >= k) => Val::I32(zero),
                        None => Val::I32(zero),
                    };
                    self.l.vals.insert(v, val);
                }
                Reg::Scc => {
                    self.l.vals.insert(v, Val::Bit(self.l.s.m.bool(false)));
                }
                Reg::V(_) => {
                    let pair = match io_inputs.get(&v) {
                        Some(&Input::ThreadIdInGroup(0)) => self.tid,
                        Some(&Input::ThreadIdInGroup(1 | 2)) | None => (zero, zero),
                        Some(_) => return Err("unsupported compute VGPR input in dual_lane"),
                    };
                    self.vvals.insert(v, pair);
                }
            }
        }
        Ok(())
    }

    fn create_phis(&mut self) -> Result<(), Why> {
        let i32t = self.l.s.t.i32;
        let i1t = self.l.s.t.i1;
        for (b, block) in self.l.x.p.blocks.iter().enumerate() {
            let db = self.dx_block[b];
            for (pi, phi) in block.phis.iter().enumerate() {
                match phi.reg {
                    Reg::S(_) => {
                        let p = self.l.s.m.phi(db, i32t);
                        self.l.vals.insert(phi.value, Val::I32(p));
                        self.pending_phis.push((p, b, pi, None));
                    }
                    Reg::Scc => {
                        let p = self.l.s.m.phi(db, i1t);
                        self.l.vals.insert(phi.value, Val::Bit(p));
                        self.pending_phis.push((p, b, pi, None));
                    }
                    Reg::V(_) => {
                        let lo = self.l.s.m.phi(db, i32t);
                        let hi = self.l.s.m.phi(db, i32t);
                        self.vvals.insert(phi.value, (lo, hi));
                        self.pending_phis.push((lo, b, pi, Some(false)));
                        self.pending_phis.push((hi, b, pi, Some(true)));
                    }
                }
            }
        }
        Ok(())
    }

    fn sval(&mut self, v: Value) -> Result<V, Why> {
        self.l.i32_of(v)
    }

    fn scc_val(&mut self, v: Value) -> Result<V, Why> {
        match self.l.get(v)? {
            Val::Bit(b) => Ok(b),
            Val::I32(x) => {
                let z = self.l.s.m.i32(0);
                Ok(self.l.s.m.cmp(self.l.cur, pred::NE, x, z))
            }
            Val::Missing(w) => Err(w),
        }
    }

    fn vval(&self, v: Value) -> Result<(V, V), Why> {
        self.vvals.get(&v).copied().ok_or("undefined dual-lane VGPR value")
    }

    /// Reads the current `(exec_lo, exec_hi)` pair from `inst`.
    fn exec_masks(&mut self, inst: &Inst) -> Result<(V, V), Why> {
        let lo = match inst.read(Reg::S(EXEC)) {
            Some(v) => self.sval(v)?,
            None => self.l.s.m.i32(u32::MAX),
        };
        let hi = match inst.read(Reg::S(EXEC + 1)) {
            Some(v) => self.sval(v)?,
            None => self.l.s.m.i32(u32::MAX),
        };
        Ok((lo, hi))
    }

    /// Computes `(active_lo: i1, active_hi: i1)` for this host thread from `EXEC`.
    fn active_bits(&mut self, inst: &Inst) -> Result<(V, V), Why> {
        let (elo, ehi) = self.exec_masks(inst)?;
        let c = self.l.cur;
        let z = self.l.s.m.i32(0);
        let ml = self.l.s.m.bin(c, Bin::And, elo, self.lane_bit);
        let mh = self.l.s.m.bin(c, Bin::And, ehi, self.lane_bit);
        let alo = self.l.s.m.cmp(c, pred::NE, ml, z);
        let ahi = self.l.s.m.cmp(c, pred::NE, mh, z);
        Ok((alo, ahi))
    }

    /// Reads a 32-bit operand as a `(lo, hi)` pair (scalars/constants broadcast).
    fn vop(&mut self, inst: &Inst, op: &Operand) -> Result<(V, V), Why> {
        match *op {
            Operand::Vector { reg, .. } => {
                let v = inst.read(Reg::V(reg)).ok_or("unread VGPR operand")?;
                self.vval(v)
            }
            Operand::Scalar { code: NULL, .. } => {
                let z = self.l.s.m.i32(0);
                Ok((z, z))
            }
            Operand::Scalar { code, .. } => {
                let v = inst.read(Reg::S(code)).ok_or("unread SGPR operand")?;
                let s = self.sval(v)?;
                Ok((s, s))
            }
            Operand::Const(253) => {
                let v = inst.read(Reg::Scc).ok_or("unread SCC operand")?;
                let b = self.scc_val(v)?;
                let x = self.l.s.m.cast(self.l.cur, Cast::ZExt, b, self.l.s.t.i32);
                Ok((x, x))
            }
            Operand::Const(c) => {
                let x = crate::resource::inline(c).ok_or("unsupported special operand in dual_lane")?;
                let k = self.l.s.m.i32(x);
                Ok((k, k))
            }
            Operand::Literal(x) => {
                let k = self.l.s.m.i32(x);
                Ok((k, k))
            }
            Operand::Attr { .. } => Err("attribute operand in compute dual_lane"),
        }
    }

    /// Reads a 64-bit scalar operand as `(lo, hi)` (inline constants sign-extend).
    fn sop_pair(&mut self, inst: &Inst, op: &Operand, signed_lit: bool) -> Result<(V, V), Why> {
        match *op {
            Operand::Scalar { code: NULL, .. } => {
                let z = self.l.s.m.i32(0);
                Ok((z, z))
            }
            Operand::Scalar { code, .. } => {
                let vlo = inst.read(Reg::S(code)).ok_or("unread 64-bit scalar lo")?;
                let vhi = inst.read(Reg::S(code + 1)).ok_or("unread 64-bit scalar hi")?;
                Ok((self.sval(vlo)?, self.sval(vhi)?))
            }
            Operand::Const(k) => {
                let x = crate::resource::inline(k).ok_or("special 64-bit const in dual_lane")?;
                let lo = self.l.s.m.i32(x);
                let hi = self.l.s.m.i32(if (x as i32) < 0 { u32::MAX } else { 0 });
                Ok((lo, hi))
            }
            Operand::Literal(x) => {
                let lo = self.l.s.m.i32(x);
                let hi = self.l.s.m.i32(if signed_lit && (x as i32) < 0 { u32::MAX } else { 0 });
                Ok((lo, hi))
            }
            _ => Err("non-scalar 64-bit operand in dual_lane"),
        }
    }

    /// Writes `(new_lo, new_hi)` to `Reg::V(reg)`, preserving disabled lanes from
    /// any explicit old-value read on `inst`.
    fn write_v(&mut self, inst: &Inst, reg: u8, new_lo: V, new_hi: V, active: (V, V)) -> Result<(), Why> {
        let Some(dst) = inst.write(Reg::V(reg)) else {
            return Ok(());
        };
        let out = if let Some(old_v) = inst.read(Reg::V(reg)) {
            let (old_lo, old_hi) = self.vval(old_v)?;
            let c = self.l.cur;
            (
                self.l.s.m.select(c, active.0, new_lo, old_lo),
                self.l.s.m.select(c, active.1, new_hi, old_hi),
            )
        } else {
            (new_lo, new_hi)
        };
        self.vvals.insert(dst, out);
        Ok(())
    }

    fn lower_block(&mut self, b: usize) -> Result<(), Why> {
        self.l.cur = self.dx_block[b];
        self.l.cur_ir = b;
        let block = &self.l.x.p.blocks[b];
        let last_is_branch = matches!(block.exit, Exit::Branch { .. });
        let body_len = if last_is_branch {
            block.insts.len().saturating_sub(1)
        } else {
            block.insts.len()
        };

        for i in 0..body_len {
            let inst = &self.l.x.p.blocks[b].insts[i];
            self.lower_inst(inst, b, i)?;
        }

        // Terminate the DXIL block according to the IR block's exit.
        let exit = self.l.x.p.blocks[b].exit;
        match exit {
            Exit::Jump(target) => {
                let c = self.l.cur;
                self.tail_block[b] = Some(c);
                self.l.s.m.terminate(c, Term::Br(self.dx_block[target]));
            }
            Exit::End => {
                let c = self.l.cur;
                self.tail_block[b] = Some(c);
                self.l.s.m.terminate(c, Term::Ret);
            }
            Exit::Branch { taken, not_taken } => {
                let br = self.l.x.p.blocks[b].insts.last().ok_or("missing branch instruction")?;
                let cond = self.branch_cond(br)?;
                let c = self.l.cur;
                self.tail_block[b] = Some(c);
                self.l.s.m.terminate(c, Term::CondBr(cond, self.dx_block[taken], self.dx_block[not_taken]));
            }
            Exit::Indirect => return Err("indirect exit in dual_lane"),
        }
        Ok(())
    }

    fn branch_cond(&mut self, inst: &Inst) -> Result<V, Why> {
        let c = self.l.cur;
        let z = self.l.s.m.i32(0);
        let one = self.l.s.m.bool(true);
        match inst.name() {
            "s_cbranch_scc1" => {
                let v = inst.read(Reg::Scc).ok_or("branch missing SCC")?;
                self.scc_val(v)
            }
            "s_cbranch_scc0" => {
                let v = inst.read(Reg::Scc).ok_or("branch missing SCC")?;
                let s = self.scc_val(v)?;
                Ok(self.l.s.m.bin(c, Bin::Xor, s, one))
            }
            "s_cbranch_vccz" | "s_cbranch_vccnz" => {
                let lo = self.sval(inst.read(Reg::S(VCC)).ok_or("branch missing VCC lo")?)?;
                let hi = self.sval(inst.read(Reg::S(VCC + 1)).ok_or("branch missing VCC hi")?)?;
                let both = self.l.s.m.bin(c, Bin::Or, lo, hi);
                let p = if inst.name() == "s_cbranch_vccz" { pred::EQ } else { pred::NE };
                Ok(self.l.s.m.cmp(c, p, both, z))
            }
            "s_cbranch_execz" | "s_cbranch_execnz" => {
                let (lo, hi) = self.exec_masks(inst)?;
                let both = self.l.s.m.bin(c, Bin::Or, lo, hi);
                let p = if inst.name() == "s_cbranch_execz" { pred::EQ } else { pred::NE };
                Ok(self.l.s.m.cmp(c, p, both, z))
            }
            _ => Err("unsupported branch in dual_lane"),
        }
    }

    fn lower_inst(&mut self, inst: &Inst, b: usize, i: usize) -> Result<(), Why> {
        let name = inst.name();
        if matches!(
            name,
            "s_nop"
                | "v_nop"
                | "s_endpgm"
                | "s_branch"
                | "s_inst_prefetch"
                | "s_waitcnt"
                | "s_waitcnt_vscnt"
                | "s_waitcnt_expcnt"
                | "s_waitcnt_lgkmcnt"
                | "s_waitcnt_vmcnt"
                | "buffer_gl0_inv"
                | "buffer_gl1_inv"
        ) {
            return Ok(());
        }
        match &inst.fields {
            Fields::Sopp { .. } if name == "s_barrier" => {
                // Every host lane of every warp executes every block in lockstep,
                // so hardware threadgroup barrier is always uniform & safe.
                let mode = if self.l.writes_uavs { 1 | 2 | 8 } else { 1 | 8 };
                let m = self.l.s.m.i32(mode);
                let void = self.l.s.t.void;
                let c = self.l.cur;
                self.l.s.op(c, "barrier", Attr::NoDuplicate, void, 80, &[m]);
                Ok(())
            }
            Fields::Sopp { .. } => Err("unsupported sopp in dual_lane"),
            Fields::Sop { .. } => self.lower_sop(inst),
            Fields::Smem { .. } => {
                if let Err(why) = self.l.smem(inst, (b, i)) {
                    for &(_, v) in &inst.writes {
                        self.l.vals.insert(v, Val::Missing(why));
                    }
                }
                Ok(())
            }
            Fields::Valu(_) => self.lower_valu(inst),
            Fields::Ds { .. } => self.lower_ds(inst),
            Fields::Buffer { .. } => self.lower_buffer(inst, b, i),
            _ => Err("unsupported instruction class in dual_lane"),
        }
    }

    fn lower_sop(&mut self, inst: &Inst) -> Result<(), Why> {
        let Fields::Sop { dst, src, .. } = &inst.fields else {
            unreachable!()
        };
        let name = inst.name();
        let wide = name.ends_with("_b64") || name.ends_with("_u64") || name.ends_with("_i64");
        let writes_exec = inst.write(Reg::S(EXEC)).is_some();
        if !wide && !writes_exec {
            // Plain 32-bit scalar op: delegate directly to Lower::sop (with mask check disabled
            // for any value that happened to appear in Structured::masks).
            let dst_code = match dst {
                Some(Operand::Scalar { code, .. }) => Some(*code),
                _ => None,
            };
            let lo = dst_code.and_then(|c| inst.write(Reg::S(c)));
            if !self.l.is_mask(lo) {
                return self.l.sop(inst);
            }
        }
        let c = self.l.cur;
        let ones = self.l.s.m.i32(u32::MAX);
        let zero = self.l.s.m.i32(0);
        let dst_code = match dst {
            Some(Operand::Scalar { code, .. }) if *code != NULL => Some(*code),
            _ => None,
        };
        let dst_lo = dst_code.and_then(|code| inst.write(Reg::S(code)));
        let dst_hi = dst_code.and_then(|code| inst.write(Reg::S(code + 1)));
        let scc = inst.write(Reg::Scc);

        let set_s = |l: &mut Lower<'_>, v: Option<Value>, x: V| {
            if let Some(v) = v {
                l.vals.insert(v, Val::I32(x));
            }
        };
        let set_scc = |l: &mut Lower<'_>, v: Option<Value>, x: V| {
            if let Some(v) = v {
                l.vals.insert(v, Val::Bit(x));
            }
        };
        let nonzero = |l: &mut Lower<'_>, a: V, b: V| {
            let o = l.s.m.bin(c, Bin::Or, a, b);
            l.s.m.cmp(c, pred::NE, o, zero)
        };

        if let Some(op_prefix) = name.strip_suffix("_saveexec_b64").or_else(|| name.strip_suffix("_wrexec_b64")) {
            let is_save = name.ends_with("_saveexec_b64");
            let (elo, ehi) = self.exec_masks(inst)?;
            let (slo, shi) = self.sop_pair(inst, src.first().ok_or("saveexec src")?, false)?;
            let (nlo, nhi) = match op_prefix {
                "s_and" => (
                    self.l.s.m.bin(c, Bin::And, slo, elo),
                    self.l.s.m.bin(c, Bin::And, shi, ehi),
                ),
                "s_or" => (
                    self.l.s.m.bin(c, Bin::Or, slo, elo),
                    self.l.s.m.bin(c, Bin::Or, shi, ehi),
                ),
                "s_xor" => (
                    self.l.s.m.bin(c, Bin::Xor, slo, elo),
                    self.l.s.m.bin(c, Bin::Xor, shi, ehi),
                ),
                "s_andn2" => {
                    let nelo = self.l.s.m.bin(c, Bin::Xor, elo, ones);
                    let nehi = self.l.s.m.bin(c, Bin::Xor, ehi, ones);
                    (
                        self.l.s.m.bin(c, Bin::And, slo, nelo),
                        self.l.s.m.bin(c, Bin::And, shi, nehi),
                    )
                }
                "s_andn1" => {
                    let nslo = self.l.s.m.bin(c, Bin::Xor, slo, ones);
                    let nshi = self.l.s.m.bin(c, Bin::Xor, shi, ones);
                    (
                        self.l.s.m.bin(c, Bin::And, nslo, elo),
                        self.l.s.m.bin(c, Bin::And, nshi, ehi),
                    )
                }
                "s_orn2" => {
                    let nelo = self.l.s.m.bin(c, Bin::Xor, elo, ones);
                    let nehi = self.l.s.m.bin(c, Bin::Xor, ehi, ones);
                    (
                        self.l.s.m.bin(c, Bin::Or, slo, nelo),
                        self.l.s.m.bin(c, Bin::Or, shi, nehi),
                    )
                }
                "s_orn1" => {
                    let nslo = self.l.s.m.bin(c, Bin::Xor, slo, ones);
                    let nshi = self.l.s.m.bin(c, Bin::Xor, shi, ones);
                    (
                        self.l.s.m.bin(c, Bin::Or, nslo, elo),
                        self.l.s.m.bin(c, Bin::Or, nshi, ehi),
                    )
                }
                "s_nand" => {
                    let alo = self.l.s.m.bin(c, Bin::And, slo, elo);
                    let ahi = self.l.s.m.bin(c, Bin::And, shi, ehi);
                    (
                        self.l.s.m.bin(c, Bin::Xor, alo, ones),
                        self.l.s.m.bin(c, Bin::Xor, ahi, ones),
                    )
                }
                "s_nor" => {
                    let olo = self.l.s.m.bin(c, Bin::Or, slo, elo);
                    let ohi = self.l.s.m.bin(c, Bin::Or, shi, ehi);
                    (
                        self.l.s.m.bin(c, Bin::Xor, olo, ones),
                        self.l.s.m.bin(c, Bin::Xor, ohi, ones),
                    )
                }
                "s_xnor" => {
                    let xlo = self.l.s.m.bin(c, Bin::Xor, slo, elo);
                    let xhi = self.l.s.m.bin(c, Bin::Xor, shi, ehi);
                    (
                        self.l.s.m.bin(c, Bin::Xor, xlo, ones),
                        self.l.s.m.bin(c, Bin::Xor, xhi, ones),
                    )
                }
                _ => return Err("unsupported saveexec in dual_lane"),
            };
            if is_save {
                set_s(&mut self.l, dst_lo, elo);
                set_s(&mut self.l, dst_hi, ehi);
            } else {
                set_s(&mut self.l, dst_lo, nlo);
                set_s(&mut self.l, dst_hi, nhi);
            }
            set_s(&mut self.l, inst.write(Reg::S(EXEC)), nlo);
            set_s(&mut self.l, inst.write(Reg::S(EXEC + 1)), nhi);
            let nz = nonzero(&mut self.l, nlo, nhi);
            set_scc(&mut self.l, scc, nz);
            return Ok(());
        }

        match name {
            "s_mov_b64" => {
                let (a, b) = self.sop_pair(inst, src.first().ok_or("s_mov_b64 src")?, false)?;
                set_s(&mut self.l, dst_lo, a);
                set_s(&mut self.l, dst_hi, b);
                Ok(())
            }
            "s_cselect_b64" => {
                let cond = self.scc_val(inst.read(Reg::Scc).ok_or("s_cselect_b64 scc")?)?;
                let (alo, ahi) = self.sop_pair(inst, src.first().ok_or("s_cselect_b64 src0")?, false)?;
                let (blo, bhi) = self.sop_pair(inst, src.get(1).ok_or("s_cselect_b64 src1")?, false)?;
                let rlo = self.l.s.m.select(c, cond, alo, blo);
                let rhi = self.l.s.m.select(c, cond, ahi, bhi);
                set_s(&mut self.l, dst_lo, rlo);
                set_s(&mut self.l, dst_hi, rhi);
                Ok(())
            }
            "s_and_b64" | "s_or_b64" | "s_xor_b64" | "s_andn2_b64" | "s_orn2_b64"
            | "s_nand_b64" | "s_nor_b64" | "s_xnor_b64" | "s_not_b64" => {
                let (alo, ahi) = self.sop_pair(inst, src.first().ok_or("sop64 src0")?, false)?;
                let (rlo, rhi) = if name == "s_not_b64" {
                    (
                        self.l.s.m.bin(c, Bin::Xor, alo, ones),
                        self.l.s.m.bin(c, Bin::Xor, ahi, ones),
                    )
                } else {
                    let (mut blo, mut bhi) = self.sop_pair(inst, src.get(1).ok_or("sop64 src1")?, false)?;
                    if name.contains("n2") {
                        blo = self.l.s.m.bin(c, Bin::Xor, blo, ones);
                        bhi = self.l.s.m.bin(c, Bin::Xor, bhi, ones);
                    }
                    let op = match &name[2..5] {
                        "and" | "nan" => Bin::And,
                        "or_" | "orn" | "nor" => Bin::Or,
                        _ => Bin::Xor,
                    };
                    let mut xlo = self.l.s.m.bin(c, op, alo, blo);
                    let mut xhi = self.l.s.m.bin(c, op, ahi, bhi);
                    if matches!(name, "s_nand_b64" | "s_nor_b64" | "s_xnor_b64") {
                        xlo = self.l.s.m.bin(c, Bin::Xor, xlo, ones);
                        xhi = self.l.s.m.bin(c, Bin::Xor, xhi, ones);
                    }
                    (xlo, xhi)
                };
                set_s(&mut self.l, dst_lo, rlo);
                set_s(&mut self.l, dst_hi, rhi);
                let nz = nonzero(&mut self.l, rlo, rhi);
                set_scc(&mut self.l, scc, nz);
                Ok(())
            }
            "s_bcnt1_i32_b64" => {
                let (alo, ahi) = self.sop_pair(inst, src.first().ok_or("s_bcnt1 src")?, false)?;
                let i32t = self.l.s.t.i32;
                let na = self.l.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 31, &[alo]);
                let nb = self.l.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 31, &[ahi]);
                let r = self.l.s.m.bin(c, Bin::Add, na, nb);
                set_s(&mut self.l, dst_lo, r);
                let nz = self.l.s.m.cmp(c, pred::NE, r, zero);
                set_scc(&mut self.l, scc, nz);
                Ok(())
            }
            "s_ff1_i32_b64" => {
                let (alo, ahi) = self.sop_pair(inst, src.first().ok_or("s_ff1 src")?, false)?;
                let i32t = self.l.s.t.i32;
                let flo = self.l.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 32, &[alo]);
                let fhi = self.l.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 32, &[ahi]);
                let k32 = self.l.s.m.i32(32);
                let hi_none = self.l.s.m.cmp(c, pred::EQ, ahi, zero);
                let fhi_plus = self.l.s.m.bin(c, Bin::Add, fhi, k32);
                let hi_res = self.l.s.m.select(c, hi_none, ones, fhi_plus);
                let lo_some = self.l.s.m.cmp(c, pred::NE, alo, zero);
                let r = self.l.s.m.select(c, lo_some, flo, hi_res);
                set_s(&mut self.l, dst_lo, r);
                Ok(())
            }
            "s_cmp_eq_u64" | "s_cmp_lg_u64" => {
                let (alo, ahi) = self.sop_pair(inst, src.first().ok_or("s_cmp64 src0")?, false)?;
                let (blo, bhi) = self.sop_pair(inst, src.get(1).ok_or("s_cmp64 src1")?, false)?;
                let eq_lo = self.l.s.m.cmp(c, pred::EQ, alo, blo);
                let eq_hi = self.l.s.m.cmp(c, pred::EQ, ahi, bhi);
                let eq = self.l.s.m.bin(c, Bin::And, eq_lo, eq_hi);
                let r = if name == "s_cmp_lg_u64" {
                    let t = self.l.s.m.bool(true);
                    self.l.s.m.bin(c, Bin::Xor, eq, t)
                } else {
                    eq
                };
                set_scc(&mut self.l, scc, r);
                Ok(())
            }
            _ => Err("unsupported 64-bit sop in dual_lane"),
        }
    }

    fn lower_valu(&mut self, inst: &Inst) -> Result<(), Why> {
        let Fields::Valu(v) = &inst.fields else {
            unreachable!()
        };
        if v.sdwa.is_some()
            || v.dpp.is_some()
            || v.neg != 0
            || v.abs != 0
            || v.neg_hi != 0
            || v.opsel != 0
            || v.opsel_hi != 0
            || v.clamp
            || v.omod != 0
        {
            return Err("valu modifier in dual_lane");
        }
        let name = inst.name();
        let c = self.l.cur;
        let i32t = self.l.s.t.i32;

        // Cross-lane scalar-result instructions.
        if name == "v_readfirstlane_b32" {
            let (slo, shi) = self.vop(inst, v.src.first().ok_or("readfirstlane src")?)?;
            let (elo, ehi) = self.exec_masks(inst)?;
            let zero = self.l.s.m.i32(0);
            let k31 = self.l.s.m.i32(31);
            let has_lo = self.l.s.m.cmp(c, pred::NE, elo, zero);
            let blo = self.l.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 32, &[elo]);
            let bhi = self.l.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 32, &[ehi]);
            let lane = self.l.s.m.select(c, has_lo, blo, bhi);
            let lane = self.l.s.m.bin(c, Bin::And, lane, k31);
            let rlo = self.l.s.op(c, "waveReadLaneAt.i32", Attr::NoUnwind, i32t, 117, &[slo, lane]);
            let rhi = self.l.s.op(c, "waveReadLaneAt.i32", Attr::NoUnwind, i32t, 117, &[shi, lane]);
            let res = self.l.s.m.select(c, has_lo, rlo, rhi);
            if let Some(Operand::Scalar { code, .. }) = v.dst
                && let Some(dv) = inst.write(Reg::S(code))
            {
                self.l.vals.insert(dv, Val::I32(res));
            }
            return Ok(());
        }
        if name == "v_readlane_b32" {
            let (slo, shi) = self.vop(inst, v.src.first().ok_or("readlane src")?)?;
            let (lane_s, _) = self.vop(inst, v.src.get(1).ok_or("readlane lane")?)?;
            let k31 = self.l.s.m.i32(31);
            let k32 = self.l.s.m.i32(32);
            let zero = self.l.s.m.i32(0);
            let idx = self.l.s.m.bin(c, Bin::And, lane_s, k31);
            let hi_bit = self.l.s.m.bin(c, Bin::And, lane_s, k32);
            let is_hi = self.l.s.m.cmp(c, pred::NE, hi_bit, zero);
            let rlo = self.l.s.op(c, "waveReadLaneAt.i32", Attr::NoUnwind, i32t, 117, &[slo, idx]);
            let rhi = self.l.s.op(c, "waveReadLaneAt.i32", Attr::NoUnwind, i32t, 117, &[shi, idx]);
            let res = self.l.s.m.select(c, is_hi, rhi, rlo);
            if let Some(Operand::Scalar { code, .. }) = v.dst
                && let Some(dv) = inst.write(Reg::S(code))
            {
                self.l.vals.insert(dv, Val::I32(res));
            }
            return Ok(());
        }

        // Vector compares: v_cmp_* and v_cmpx_*.
        if let Some(rest) = name.strip_prefix("v_cmp_").or_else(|| name.strip_prefix("v_cmpx_")) {
            let cmpx = name.starts_with("v_cmpx_");
            let p = match rest {
                "eq_u32" | "eq_i32" => pred::EQ,
                "ne_u32" | "ne_i32" | "lg_u32" | "lg_i32" => pred::NE,
                "lt_u32" => pred::IULT,
                "le_u32" => pred::IULE,
                "gt_u32" => pred::IUGT,
                "ge_u32" => pred::IUGE,
                "lt_i32" => pred::SLT,
                "le_i32" => pred::SLE,
                "gt_i32" => pred::SGT,
                "ge_i32" => pred::SGE,
                _ => return Err("unsupported v_cmp in dual_lane"),
            };
            let (alo, ahi) = self.vop(inst, v.src.first().ok_or("v_cmp src0")?)?;
            let (blo, bhi) = self.vop(inst, v.src.get(1).ok_or("v_cmp src1")?)?;
            let (elo, ehi) = self.exec_masks(inst)?;
            let clo = self.l.s.m.cmp(c, p, alo, blo);
            let chi = self.l.s.m.cmp(c, p, ahi, bhi);
            let four = self.l.s.m.named_struct("dx.types.fouri32", vec![i32t; 4]);
            let rlo = self.l.s.op(c, "waveActiveBallot", Attr::NoUnwind, four, 116, &[clo]);
            let rhi = self.l.s.op(c, "waveActiveBallot", Attr::NoUnwind, four, 116, &[chi]);
            let blo_mask = self.l.s.m.extract(c, rlo, 0);
            let bhi_mask = self.l.s.m.extract(c, rhi, 0);
            let out_lo = self.l.s.m.bin(c, Bin::And, blo_mask, elo);
            let out_hi = self.l.s.m.bin(c, Bin::And, bhi_mask, ehi);
            if let Some(Operand::Scalar { code, .. }) = v.dst {
                if let Some(dv) = inst.write(Reg::S(code)) {
                    self.l.vals.insert(dv, Val::I32(out_lo));
                }
                if let Some(dv) = inst.write(Reg::S(code + 1)) {
                    self.l.vals.insert(dv, Val::I32(out_hi));
                }
            }
            if cmpx {
                if let Some(dv) = inst.write(Reg::S(EXEC)) {
                    self.l.vals.insert(dv, Val::I32(out_lo));
                }
                if let Some(dv) = inst.write(Reg::S(EXEC + 1)) {
                    self.l.vals.insert(dv, Val::I32(out_hi));
                }
            }
            return Ok(());
        }

        let Some(Operand::Vector { reg: dst_reg, .. }) = v.dst else {
            return Err("non-VGPR VALU dst in dual_lane");
        };
        let active = self.active_bits(inst)?;

        // Masked bitcount (lane prefix counts across 64 lanes).
        if name == "v_mbcnt_lo_u32_b32" {
            let (mlo, mhi) = self.vop(inst, v.src.first().ok_or("mbcnt_lo src0")?)?;
            let (alo, ahi) = self.vop(inst, v.src.get(1).ok_or("mbcnt_lo src1")?)?;
            let masked_lo = self.l.s.m.bin(c, Bin::And, mlo, self.lane_lo_mask);
            let cnt_lo = self.l.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 31, &[masked_lo]);
            // For lanes 32..63, all 32 bits of src0 are below the lane.
            let cnt_hi = self.l.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 31, &[mhi]);
            let rlo = self.l.s.m.bin(c, Bin::Add, cnt_lo, alo);
            let rhi = self.l.s.m.bin(c, Bin::Add, cnt_hi, ahi);
            return self.write_v(inst, dst_reg, rlo, rhi, active);
        }
        if name == "v_mbcnt_hi_u32_b32" {
            let (_, mhi) = self.vop(inst, v.src.first().ok_or("mbcnt_hi src0")?)?;
            let (alo, ahi) = self.vop(inst, v.src.get(1).ok_or("mbcnt_hi src1")?)?;
            // For lanes 0..31, no bits of src0 (lanes 32..63) are below the lane.
            let masked_hi = self.l.s.m.bin(c, Bin::And, mhi, self.lane_lo_mask);
            let cnt_hi = self.l.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 31, &[masked_hi]);
            let rhi = self.l.s.m.bin(c, Bin::Add, cnt_hi, ahi);
            return self.write_v(inst, dst_reg, alo, rhi, active);
        }

        if name == "v_cndmask_b32" {
            let (a0, a1) = self.vop(inst, v.src.first().ok_or("cndmask src0")?)?;
            let (b0, b1) = self.vop(inst, v.src.get(1).ok_or("cndmask src1")?)?;
            let (mlo, mhi) = self.sop_pair(inst, v.src.get(2).ok_or("cndmask mask")?, false)?;
            let z = self.l.s.m.i32(0);
            let bl = self.l.s.m.bin(c, Bin::And, mlo, self.lane_bit);
            let bh = self.l.s.m.bin(c, Bin::And, mhi, self.lane_bit);
            let cl = self.l.s.m.cmp(c, pred::NE, bl, z);
            let ch = self.l.s.m.cmp(c, pred::NE, bh, z);
            let rlo = self.l.s.m.select(c, cl, b0, a0);
            let rhi = self.l.s.m.select(c, ch, b1, a1);
            return self.write_v(inst, dst_reg, rlo, rhi, active);
        }

        // Standard per-lane vector integer ALU (identical operation on lo and hi).
        let (rlo, rhi) = match name {
            "v_mov_b32" => self.vop(inst, v.src.first().ok_or("v_mov src")?)?,
            "v_not_b32" => {
                let (a0, a1) = self.vop(inst, v.src.first().ok_or("v_not src")?)?;
                let ones = self.l.s.m.i32(u32::MAX);
                (
                    self.l.s.m.bin(c, Bin::Xor, a0, ones),
                    self.l.s.m.bin(c, Bin::Xor, a1, ones),
                )
            }
            "v_add_nc_u32" | "v_sub_nc_u32" | "v_subrev_nc_u32" | "v_and_b32" | "v_or_b32" | "v_xor_b32"
            | "v_mul_lo_u32" => {
                let (a0, a1) = self.vop(inst, v.src.first().ok_or("valu src0")?)?;
                let (b0, b1) = self.vop(inst, v.src.get(1).ok_or("valu src1")?)?;
                let (x0, x1, y0, y1, op) = match name {
                    "v_add_nc_u32" => (a0, a1, b0, b1, Bin::Add),
                    "v_sub_nc_u32" => (a0, a1, b0, b1, Bin::Sub),
                    "v_subrev_nc_u32" => (b0, b1, a0, a1, Bin::Sub),
                    "v_and_b32" => (a0, a1, b0, b1, Bin::And),
                    "v_or_b32" => (a0, a1, b0, b1, Bin::Or),
                    "v_xor_b32" => (a0, a1, b0, b1, Bin::Xor),
                    _ => (a0, a1, b0, b1, Bin::Mul),
                };
                (self.l.s.m.bin(c, op, x0, y0), self.l.s.m.bin(c, op, x1, y1))
            }
            "v_lshlrev_b32" | "v_lshrrev_b32" | "v_ashrrev_i32" => {
                let (s0, s1) = self.vop(inst, v.src.first().ok_or("shift amt")?)?;
                let (a0, a1) = self.vop(inst, v.src.get(1).ok_or("shift val")?)?;
                let k31 = self.l.s.m.i32(31);
                let s0 = self.l.s.m.bin(c, Bin::And, s0, k31);
                let s1 = self.l.s.m.bin(c, Bin::And, s1, k31);
                let op = match name {
                    "v_lshlrev_b32" => Bin::Shl,
                    "v_lshrrev_b32" => Bin::LShr,
                    _ => Bin::AShr,
                };
                (self.l.s.m.bin(c, op, a0, s0), self.l.s.m.bin(c, op, a1, s1))
            }
            "v_add3_u32" => {
                let (a0, a1) = self.vop(inst, v.src.first().ok_or("add3 src0")?)?;
                let (b0, b1) = self.vop(inst, v.src.get(1).ok_or("add3 src1")?)?;
                let (c0, c1) = self.vop(inst, v.src.get(2).ok_or("add3 src2")?)?;
                let t0 = self.l.s.m.bin(c, Bin::Add, a0, b0);
                let t1 = self.l.s.m.bin(c, Bin::Add, a1, b1);
                (self.l.s.m.bin(c, Bin::Add, t0, c0), self.l.s.m.bin(c, Bin::Add, t1, c1))
            }
            "v_or3_b32" => {
                let (a0, a1) = self.vop(inst, v.src.first().ok_or("or3 src0")?)?;
                let (b0, b1) = self.vop(inst, v.src.get(1).ok_or("or3 src1")?)?;
                let (c0, c1) = self.vop(inst, v.src.get(2).ok_or("or3 src2")?)?;
                let t0 = self.l.s.m.bin(c, Bin::Or, a0, b0);
                let t1 = self.l.s.m.bin(c, Bin::Or, a1, b1);
                (self.l.s.m.bin(c, Bin::Or, t0, c0), self.l.s.m.bin(c, Bin::Or, t1, c1))
            }
            "v_and_or_b32" => {
                let (a0, a1) = self.vop(inst, v.src.first().ok_or("and_or src0")?)?;
                let (b0, b1) = self.vop(inst, v.src.get(1).ok_or("and_or src1")?)?;
                let (c0, c1) = self.vop(inst, v.src.get(2).ok_or("and_or src2")?)?;
                let t0 = self.l.s.m.bin(c, Bin::And, a0, b0);
                let t1 = self.l.s.m.bin(c, Bin::And, a1, b1);
                (self.l.s.m.bin(c, Bin::Or, t0, c0), self.l.s.m.bin(c, Bin::Or, t1, c1))
            }
            "v_lshl_add_u32" | "v_lshl_or_b32" => {
                let (a0, a1) = self.vop(inst, v.src.first().ok_or("lshl_op src0")?)?;
                let (s0, s1) = self.vop(inst, v.src.get(1).ok_or("lshl_op src1")?)?;
                let (c0, c1) = self.vop(inst, v.src.get(2).ok_or("lshl_op src2")?)?;
                let k31 = self.l.s.m.i32(31);
                let s0 = self.l.s.m.bin(c, Bin::And, s0, k31);
                let s1 = self.l.s.m.bin(c, Bin::And, s1, k31);
                let t0 = self.l.s.m.bin(c, Bin::Shl, a0, s0);
                let t1 = self.l.s.m.bin(c, Bin::Shl, a1, s1);
                let op = if name == "v_lshl_add_u32" { Bin::Add } else { Bin::Or };
                (self.l.s.m.bin(c, op, t0, c0), self.l.s.m.bin(c, op, t1, c1))
            }
            "v_min_u32" | "v_max_u32" | "v_min_i32" | "v_max_i32" => {
                let (a0, a1) = self.vop(inst, v.src.first().ok_or("minmax src0")?)?;
                let (b0, b1) = self.vop(inst, v.src.get(1).ok_or("minmax src1")?)?;
                let dx_op = match name {
                    "v_min_u32" => 40,
                    "v_max_u32" => 39,
                    "v_min_i32" => 38,
                    _ => 37,
                };
                let r0 = self.l.s.op(c, "binary.i32", Attr::ReadNone, i32t, dx_op, &[a0, b0]);
                let r1 = self.l.s.op(c, "binary.i32", Attr::ReadNone, i32t, dx_op, &[a1, b1]);
                (r0, r1)
            }
            "v_mul_u32_u24" | "v_mad_u32_u24" => {
                let (a0, a1) = self.vop(inst, v.src.first().ok_or("u24 src0")?)?;
                let (b0, b1) = self.vop(inst, v.src.get(1).ok_or("u24 src1")?)?;
                let m24 = self.l.s.m.i32(0x00FF_FFFF);
                let a0 = self.l.s.m.bin(c, Bin::And, a0, m24);
                let a1 = self.l.s.m.bin(c, Bin::And, a1, m24);
                let b0 = self.l.s.m.bin(c, Bin::And, b0, m24);
                let b1 = self.l.s.m.bin(c, Bin::And, b1, m24);
                let p0 = self.l.s.m.bin(c, Bin::Mul, a0, b0);
                let p1 = self.l.s.m.bin(c, Bin::Mul, a1, b1);
                if name == "v_mad_u32_u24" {
                    let (c0, c1) = self.vop(inst, v.src.get(2).ok_or("u24 src2")?)?;
                    (self.l.s.m.bin(c, Bin::Add, p0, c0), self.l.s.m.bin(c, Bin::Add, p1, c1))
                } else {
                    (p0, p1)
                }
            }
            _ => return Err("unsupported valu in dual_lane"),
        };
        self.write_v(inst, dst_reg, rlo, rhi, active)
    }

    fn lds_ptr(&mut self, addr: V, bytes: u32, limit: u32) -> (V, Option<V>) {
        let c = self.l.cur;
        let o = self.l.s.m.i32(bytes);
        let at = self.l.s.m.bin(c, Bin::Add, addr, o);
        let two = self.l.s.m.i32(2);
        let index = self.l.s.m.bin(c, Bin::LShr, at, two);
        let lds = self.l.s.lds();
        if limit == 0 {
            return (self.l.s.m.element(c, lds, index), None);
        }
        let end = self.l.s.m.i32(limit);
        let inside = self.l.s.m.cmp(c, pred::IULT, index, end);
        let last = self.l.s.m.i32(limit - 1);
        let index = self.l.s.m.select(c, inside, index, last);
        (self.l.s.m.element(c, lds, index), Some(inside))
    }

    fn lower_ds(&mut self, inst: &Inst) -> Result<(), Why> {
        let Fields::Ds {
            dst,
            addr,
            data,
            offset0,
            offset1,
            gds,
        } = &inst.fields
        else {
            unreachable!()
        };
        if *gds || self.l.s.lds_dwords == 0 {
            return Err("gds or zero LDS in dual_lane");
        }
        let name = inst.name();
        if name.starts_with("ds_swizzle") || name.contains("permute") {
            return Err("ds_swizzle/permute in dual_lane");
        }
        let (addr_lo, addr_hi) = self.vop(inst, addr.as_ref().ok_or("ds addr")?)?;
        let active = self.active_bits(inst)?;
        let limit = if lds_bounds() { self.l.s.title_lds_dwords } else { 0 };
        let offset = u32::from(*offset0) | (u32::from(*offset1) << 8);
        let dst_reg = match dst {
            Some(Operand::Vector { reg, .. }) => Some(*reg),
            _ => None,
        };
        let width = |n: &str| match n.rsplit('_').next() {
            Some("b64") => 2u32,
            Some("b96") => 3,
            Some("b128") => 4,
            _ => 1,
        };
        let pair = |n: &str| -> Vec<(u32, u32)> {
            let w = width(n);
            let scale = 4 * w * if n.contains("st64") { 64 } else { 1 };
            vec![(u32::from(*offset0) * scale, w), (u32::from(*offset1) * scale, w)]
        };

        if let Some(rest) = name.strip_prefix("ds_read") {
            let elements = if rest.starts_with('2') {
                pair(name)
            } else if matches!(rest, "_b32" | "_b64" | "_b96" | "_b128") {
                vec![(offset, width(name))]
            } else {
                return Err("narrow ds_read in dual_lane");
            };
            let reg = dst_reg.ok_or("ds_read dst")?;
            let zero = self.l.s.m.i32(0);
            let mut results = Vec::new();
            for (off, w) in elements {
                for k in 0..w {
                    let byte_off = off + 4 * k;
                    let (p0, in0) = self.lds_ptr(addr_lo, byte_off, limit);
                    let mut x0 = self.l.s.m.load(self.l.cur, p0);
                    if let Some(i0) = in0 {
                        x0 = self.l.s.m.select(self.l.cur, i0, x0, zero);
                    }
                    let (p1, in1) = self.lds_ptr(addr_hi, byte_off, limit);
                    let mut x1 = self.l.s.m.load(self.l.cur, p1);
                    if let Some(i1) = in1 {
                        x1 = self.l.s.m.select(self.l.cur, i1, x1, zero);
                    }
                    results.push((x0, x1));
                }
            }
            for (n, (x0, x1)) in results.into_iter().enumerate() {
                self.write_v(inst, reg + n as u8, x0, x1, active)?;
            }
            return Ok(());
        }

        if let Some(rest) = name.strip_prefix("ds_write") {
            let elements = if rest.starts_with('2') {
                pair(name)
            } else if matches!(rest, "_b32" | "_b64" | "_b96" | "_b128") {
                vec![(offset, width(name))]
            } else {
                return Err("narrow ds_write in dual_lane");
            };
            let mut stores_lo = Vec::new();
            let mut stores_hi = Vec::new();
            for (e, (off, w)) in elements.into_iter().enumerate() {
                let Operand::Vector { reg: dreg, .. } = *data.get(e).ok_or("ds_write data")? else {
                    return Err("non-VGPR ds_write data");
                };
                for k in 0..w {
                    let v = inst.read(Reg::V(dreg + k as u8)).ok_or("unread ds_write data")?;
                    let (x0, x1) = self.vval(v)?;
                    stores_lo.push((off + 4 * k, x0));
                    stores_hi.push((off + 4 * k, x1));
                }
            }
            // Low half stores (all 32 lo lanes in lockstep), then high half stores.
            for (guard, a, stores) in [(active.0, addr_lo, &stores_lo), (active.1, addr_hi, &stores_hi)] {
                let at = self.l.begin_guarded(Some(guard));
                for &(off, x) in stores {
                    let (p, inside) = self.lds_ptr(a, off, limit);
                    let here = self.l.begin_guarded(inside);
                    self.l.s.m.store(self.l.cur, p, x);
                    self.l.end_guarded(here, &[]);
                }
                self.l.end_guarded(at, &[]);
            }
            return Ok(());
        }

        // LDS atomics (`ds_add_rtn_u32`, `ds_cmpst_rtn_b32`, etc.).
        let op = name.strip_prefix("ds_").map(|n| n.replace("_rtn", "")).ok_or("ds op")?;
        let rmw = match op.as_str() {
            "add_u32" => Some(Rmw::Add),
            "sub_u32" => Some(Rmw::Sub),
            "and_b32" => Some(Rmw::And),
            "or_b32" => Some(Rmw::Or),
            "xor_b32" => Some(Rmw::Xor),
            "min_i32" => Some(Rmw::Min),
            "max_i32" => Some(Rmw::Max),
            "min_u32" => Some(Rmw::UMin),
            "max_u32" => Some(Rmw::UMax),
            "wrxchg_b32" => Some(Rmw::Xchg),
            "cmpst_b32" => None,
            _ => return Err("unsupported ds atomic in dual_lane"),
        };
        let (v0_lo, v0_hi) = self.vop(inst, data.first().ok_or("ds atomic data0")?)?;
        let v1_pair = match data.get(1) {
            Some(d) => Some(self.vop(inst, d)?),
            None => None,
        };
        let zero = self.l.s.m.i32(0);
        let (old_lo, old_hi) = match dst_reg.and_then(|r| inst.read(Reg::V(r))) {
            Some(v) => self.vval(v)?,
            None => (zero, zero),
        };
        let mut run_half = |act: V, a: V, v0: V, v1: Option<V>, old: V| -> Result<V, Why> {
            let (p, inside) = self.lds_ptr(a, offset, limit);
            let outside = match inside {
                Some(in_b) => {
                    let missed = self.l.s.m.select(self.l.cur, act, zero, old);
                    self.l.s.m.select(self.l.cur, in_b, old, missed)
                }
                None => old,
            };
            let guard = match inside {
                Some(in_b) => self.l.s.m.bin(self.l.cur, Bin::And, act, in_b),
                None => act,
            };
            let at = self.l.begin_guarded(Some(guard));
            let r = match rmw {
                Some(op) => self.l.s.m.atomic(self.l.cur, op, p, v0),
                None => self.l.s.m.cmpxchg(self.l.cur, p, v0, v1.ok_or("ds_cmpst data1")?),
            };
            Ok(self.l.end_guarded(at, &[(r, outside)])[0])
        };
        let r_lo = run_half(active.0, addr_lo, v0_lo, v1_pair.map(|p| p.0), old_lo)?;
        let r_hi = run_half(active.1, addr_hi, v0_hi, v1_pair.map(|p| p.1), old_hi)?;
        if let Some(reg) = dst_reg
            && let Some(dst_v) = inst.write(Reg::V(reg))
        {
            self.vvals.insert(dst_v, (r_lo, r_hi));
        }
        Ok(())
    }

    fn lower_buffer(&mut self, inst: &Inst, b: usize, i: usize) -> Result<(), Why> {
        let Fields::Buffer {
            data,
            addr,
            soffset,
            offset,
            offen,
            idxen,
            format,
            lds,
            tfe,
            ..
        } = &inst.fields
        else {
            unreachable!()
        };
        if *lds || *tfe || format.is_some() {
            return Err("unsupported buffer flags in dual_lane");
        }
        let name = inst.name();
        let store = name.starts_with("buffer_store_");
        let count: u32 = match name.strip_prefix("buffer_load_").or_else(|| name.strip_prefix("buffer_store_")) {
            Some("dword") => 1,
            Some("dwordx2") => 2,
            Some("dwordx3") => 3,
            Some("dwordx4") => 4,
            _ => return Err("unsupported buffer op in dual_lane"),
        };
        let Operand::Vector { reg: areg, .. } = *addr else {
            return Err("buffer addr");
        };
        let read_v = |d: &Self, k: u8| -> Result<(V, V), Why> {
            let v = inst.read(Reg::V(areg + k)).ok_or("buffer addr reg")?;
            d.vval(v)
        };
        let index = if *idxen { Some(read_v(self, 0)?) } else { None };
        let c = self.l.cur;
        let base_off = self.l.s.m.i32(u32::from(*offset));
        let (mut off_lo, mut off_hi) = (base_off, base_off);
        if *offen {
            let (o0, o1) = read_v(self, u8::from(*idxen))?;
            off_lo = self.l.s.m.bin(c, Bin::Add, off_lo, o0);
            off_hi = self.l.s.m.bin(c, Bin::Add, off_hi, o1);
        }
        if !matches!(soffset, Operand::Scalar { code: NULL, .. } | Operand::Const(128)) {
            let (so, _) = self.vop(inst, soffset)?;
            off_lo = self.l.s.m.bin(c, Bin::Add, off_lo, so);
            off_hi = self.l.s.m.bin(c, Bin::Add, off_hi, so);
        }

        let site = (b, i);
        let src = self.l.descriptors.get(&(site, false)).copied().ok_or("untracked buffer")?;
        if self.l.root_address(src).is_some() {
            return Err("root address buffer in dual_lane");
        }
        let used = self.l.used_kind(src);
        if used.is_some_and(|u| u.kind == ResourceType::Cbv) {
            return Err("vector cbv load in dual_lane");
        }
        let (base, extra) = self.l.built_offset(src)?;
        if base != 0 {
            let kb = self.l.s.m.i32(base);
            off_lo = self.l.s.m.bin(self.l.cur, Bin::Add, off_lo, kb);
            off_hi = self.l.s.m.bin(self.l.cur, Bin::Add, off_hi, kb);
        }
        if let Some(x) = extra {
            off_lo = self.l.s.m.bin(self.l.cur, Bin::Add, off_lo, x);
            off_hi = self.l.s.m.bin(self.l.cur, Bin::Add, off_hi, x);
        }

        let mut index = index;
        if let Some(stride) = self.l.slot_stride(src)?
            && let Some((i0, i1)) = index
            && used.is_none()
        {
            let cur = self.l.cur;
            let a0 = self.l.s.m.bin(cur, Bin::Mul, i0, stride);
            let a1 = self.l.s.m.bin(cur, Bin::Mul, i1, stride);
            off_lo = self.l.s.m.bin(cur, Bin::Add, a0, off_lo);
            off_hi = self.l.s.m.bin(cur, Bin::Add, a1, off_hi);
            index = None;
        }
        if let (Some((i0, i1)), Some(u)) = (index, used)
            && u.stride >= 4
            && u.stride.is_multiple_of(4)
        {
            let cur = self.l.cur;
            let k = self.l.s.m.i32(u.stride);
            let a0 = self.l.s.m.bin(cur, Bin::Mul, i0, k);
            let a1 = self.l.s.m.bin(cur, Bin::Mul, i1, k);
            off_lo = self.l.s.m.bin(cur, Bin::Add, a0, off_lo);
            off_hi = self.l.s.m.bin(cur, Bin::Add, a1, off_hi);
            index = None;
        }
        if let Some((i0, i1)) = index {
            if used.is_some_and(|u| u.stride == 1) {
                let cur = self.l.cur;
                off_lo = self.l.s.m.bin(cur, Bin::Add, i0, off_lo);
                off_hi = self.l.s.m.bin(cur, Bin::Add, i1, off_hi);
            } else {
                return Err("indexed non-raw buffer in dual_lane");
            }
        }

        let uav = store || used.is_some_and(|u| u.kind == ResourceType::Uav);
        let mut u = if uav { 0x1000 } else { 0 };
        if uav && self.l.entry(src).is_some_and(|e| self.l.coherent.contains(&e)) {
            u |= 0x4000;
        }
        let h = self.l.handle(site, src, false, (11 | u, 0))?;
        let active = self.active_bits(inst)?;
        let iu = self.l.s.m.undef(self.l.s.t.i32);
        let mask = self.l.s.m.i8((1u8 << count) - 1);
        let align = self.l.s.m.i32(4);

        let Some(Operand::Vector { reg: dreg, .. }) = *data else {
            return Err("buffer data reg");
        };

        if store {
            let mut vals_lo = Vec::with_capacity(count as usize);
            let mut vals_hi = Vec::with_capacity(count as usize);
            for k in 0..count {
                let v = inst.read(Reg::V(dreg + k as u8)).ok_or("buffer store data")?;
                let (x0, x1) = self.vval(v)?;
                vals_lo.push(x0);
                vals_hi.push(x1);
            }
            for (guard, off, vals) in [(active.0, off_lo, &vals_lo), (active.1, off_hi, &vals_hi)] {
                let at = self.l.begin_guarded(Some(guard));
                let mut args = vec![h, off, iu];
                args.extend_from_slice(vals);
                args.resize(7, iu);
                args.push(mask);
                args.push(align);
                let void = self.l.s.t.void;
                self.l.s.op(self.l.cur, "rawBufferStore.i32", Attr::NoUnwind, void, 140, &args);
                self.l.end_guarded(at, &[]);
            }
            return Ok(());
        }

        // Guarded rawBufferLoad per half so inactive lanes never fault/OOB-read.
        let zero = self.l.s.m.i32(0);
        let mut run_load = |guard: V, off: V| -> Vec<V> {
            let at = self.l.begin_guarded(Some(guard));
            let res_ret = self.l.s.t.res_ret;
            let r = self.l.s.op(
                self.l.cur,
                "rawBufferLoad.f32",
                Attr::ReadOnly,
                res_ret,
                139,
                &[h, off, iu, mask, align],
            );
            let mut pairs = Vec::with_capacity(count as usize);
            for k in 0..count {
                let f = self.l.s.m.extract(self.l.cur, r, k);
                let x = self.l.as_int(f);
                pairs.push((x, zero));
            }
            self.l.end_guarded(at, &pairs)
        };
        let loaded_lo = run_load(active.0, off_lo);
        let loaded_hi = run_load(active.1, off_hi);
        for k in 0..count as usize {
            self.write_v(inst, dreg + k as u8, loaded_lo[k], loaded_hi[k], active)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::{ComputeIo, RootParam, UsedResource};

    #[test]
    fn dual_lane_lowers_multiwave_wave64_with_halved_threads_and_no_meet_atomics() {
        // Two console wave64 waves (128 threads) with independent loops, LDS
        // exchange across 32-lane halves, v_readlane_b32, v_readfirstlane_b32,
        // v_mbcnt_lo/hi, s_bcnt1_i32_b64, s_barrier, and raw UAV store.
        let words: [u32; 26] = [
            0x3402_0082, // v_lshlrev_b32 v1, 2, v0
            0x3A06_00BF, // v_xor_b32 v3, 63, v0
            0x3406_0682, // v_lshlrev_b32 v3, 2, v3
            0x4A04_0000, // v_add_nc_u32 v2, s0, v0
            0x2C0E_0084, // v_lshrrev_b32 v7, 4, v0
            0x4A0E_0E81, // v_add_nc_u32 v7, 1, v7
            0x7E0A_0280, // v_mov_b32 v5, 0
            0xBE8E_047E, // s_mov_b64 s[14:15], exec
            0xD834_0000,
            0x0000_0201, // loop: ds_write_b32 v1, v2
            0xD8D8_0000,
            0x0400_0003, // ds_read_b32 v4, v3
            0xBF8C_C07F, // s_waitcnt lgkmcnt(0)
            0x4A04_0902, // v_add_nc_u32 v2, v2, v4
            0x4A0A_0A81, // v_add_nc_u32 v5, 1, v5
            0x7DA8_0B07, // v_cmpx_gt_u32 exec, v7, v5
            0xBF89_FFF7, // s_cbranch_execnz loop
            0xBEFE_040E, // s_mov_b64 exec, s[14:15]
            0xBF8A_0000, // s_barrier
            0xBE86_107E, // s_bcnt1_i32_b64 s6, exec
            0x7E0C_0502, // v_readfirstlane_b32 s6, v2
            0xD760_0007,
            0x0001_7F02, // v_readlane_b32 s7, v2, 63
            0x4A04_0407, // v_add_nc_u32 v2, s7, v2
            0xE070_1000,
            0x8002_0201, // buffer_store_dword v2, v1, s[8:11], 0 offen
        ];
        let mut all_words = vec![
            0xBE85_0380, // s_mov_b32 s5, 0
            (0x3D << 26) | (0x02 << 18) | (8 << 6) | 2,
            125 << 25, // s_load_dwordx4 s[8:11], s[4:5], 0
        ];
        all_words.extend_from_slice(&words);
        all_words.push(0xBF81_0000); // s_endpgm
        let code: Vec<u8> = all_words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let native = NativeProgram {
            stage: HwStage::Cs,
            wave64: true,
            vgprs: 16,
            code,
            io: StageIo::Cs(ComputeIo {
                threads: [128, 1, 1],
                rsrc2: (5 << 1) | (1 << 15), // 5 user SGPRs + 512 B LDS
            }),
            layout: vec![
                RootParam {
                    root: RootType::Constants,
                    table_offset_dwords: 0,
                    sgprs: 4,
                    base_register: 0,
                    user_data: 0,
                    slot: 0,
                },
                RootParam {
                    root: RootType::Table,
                    table_offset_dwords: 0,
                    sgprs: 1,
                    base_register: 0,
                    user_data: 4,
                    slot: 1,
                },
            ],
            used: vec![UsedResource {
                kind: ResourceType::Uav,
                root: RootType::Table,
                table_offset_dwords: 0,
                lower_bound: 0,
                stride: 0,
                dwords: 4,
                user_data: 4,
                slot: 1,
            }],
        };
        let p = crate::ir::build(&native.code, true, native.vgprs).expect("ir::build");
        let st = crate::structure::structure(&p).expect("structure");
        let io = crate::io::raise(&p, &native).expect("io::raise");
        let res = crate::resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
        let parts = Parts {
            native: &native,
            p: &p,
            st: &st,
            io: &io,
            res: &res,
            inputs: Vec::new(),
            outputs: Vec::new(),
            prims: Vec::new(),
            mesh_stride: 0,
        };
        let was_wave = super::TEST_HOST_WAVE.replace(Some(32));
        let was_dual = TEST_DUAL_LANE.replace(Some(true));
        let lowered = try_lower(&parts, false).expect("try_lower").expect("dual-lane hit");
        assert_eq!(lowered.wave_size, Some(32));
        assert!(lowered.wave_ops);
        assert!(!lowered.dxil.is_empty());

        TEST_DUAL_LANE.set(Some(false));
        assert!(try_lower(&parts, false).expect("disabled").is_none());
        TEST_DUAL_LANE.set(was_dual);
        super::TEST_HOST_WAVE.set(was_wave);
    }
}
