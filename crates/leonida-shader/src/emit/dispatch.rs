//! Dispatch dimensions counted in threads and per-lane region helpers. With R-1 enabled,
//! physically present host lanes can meet and can be reactivated even when their initial guest
//! EXEC is clear.
use super::*;

/// Whether the title dispatches the program by a count of threads whose last
/// group may be partial: the structure builder's programs of one dimension.
/// Their lanes past the count must not count or store. With R-1 enabled,
/// host waves retain their physical lanes for exchanges and explicit reactivation,
/// and mask the initial guest EXEC instead. Explicit guest group barriers keep the previous policy.
pub(super) fn counted_in_threads(parts: &Parts) -> bool {
    let crate::native::StageIo::Cs(cs) = &parts.native.io else {
        return false;
    };
    cs.threads[0] > 1
        && cs.threads[1..] == [1, 1]
        && crate::spill::is_spilled(parts.native)
        && (!parts.native.wave64 || host_max_wave() >= 64 || super::super::rt_waves_on())
        && !parts.p.blocks.iter().flat_map(|b| &b.insts).any(|i| i.name() == "s_barrier")
}

/// Instructions that read a lane mask (not EXEC implicitly, not a lane's
/// bit) as a number.
/// Per IR block: every lane of the wave that started the program runs it – no per-lane branch
/// separates it from the entry (it lies in no lane branch's region: the blocks reachable from
/// the branch that do not post-dominate it). None with an indirect exit (not followed).
pub(super) fn all_lane_blocks(st: &Structured) -> Option<Vec<bool>> {
    all_lane_blocks_of(st, false)
}

/// [`all_lane_blocks`]; with `group`, of every console wave of the thread group: the branches
/// a console wave takes together ([`Structured::wide`]) count as per-lane branches too, as
/// two console waves of one group may take them different ways.
pub(super) fn all_lane_blocks_of(st: &Structured, group: bool) -> Option<Vec<bool>> {
    let n = st.exits.len();
    let mut all = vec![true; n];
    for (_, region) in lane_regions_of(st, group)? {
        for b in (0..n).filter(|&b| region[b]) {
            all[b] = false;
        }
    }
    Some(all)
}

/// Every per-lane branch (by its block) with its region: the blocks reachable from it that do
/// not post-dominate it, which only some lanes run. Not the branches the wave takes together
/// ([`Structured::wide`]), nor those on scalar conditions. None with an indirect exit.
fn lane_regions(st: &Structured) -> Option<Vec<(usize, Vec<bool>)>> {
    lane_regions_of(st, false)
}

/// Successor lists and post-dominator bitsets (with a virtual exit after every
/// `End`) for `st`. Returns `None` on an indirect exit.
fn post_dominators(st: &Structured) -> Option<(Vec<Vec<usize>>, Vec<Vec<u64>>)> {
    let n = st.exits.len();
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (b, e) in st.exits.iter().enumerate() {
        match *e {
            LaneExit::Jump(t) => succ[b].push(t),
            LaneExit::Branch { taken, not_taken, .. } => {
                succ[b].push(taken);
                succ[b].push(not_taken);
            }
            LaneExit::End => {}
            LaneExit::Indirect => return None,
        }
    }
    let words = n.div_ceil(64);
    let full = vec![u64::MAX; words];
    let mut pdom: Vec<Vec<u64>> = (0..n)
        .map(|b| {
            if succ[b].is_empty() {
                let mut v = vec![0; words];
                v[b / 64] |= 1 << (b % 64);
                v
            } else {
                full.clone()
            }
        })
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for b in (0..n).rev() {
            if succ[b].is_empty() {
                continue;
            }
            let mut v = full.clone();
            for &t in &succ[b] {
                for w in 0..words {
                    v[w] &= pdom[t][w];
                }
            }
            v[b / 64] |= 1 << (b % 64);
            if v != pdom[b] {
                pdom[b] = v;
                changed = true;
            }
        }
    }
    Some((succ, pdom))
}

/// [`lane_regions`]; with `group`, the wave-wide branches too ([`all_lane_blocks_of`]).
/// With console waves meeting on their own ([`with_pair_meetings`]), a branch that closes a
/// loop (the code leads back to it) is in its own region: a lane that left the loop does not
/// run it again. (Not yet for the other programs: their translations stay as they were.)
fn lane_regions_of(st: &Structured, group: bool) -> Option<Vec<(usize, Vec<bool>)>> {
    let loops = PAIR_MEETINGS.get();
    let n = st.exits.len();
    let (succ, pdom) = post_dominators(st)?;
    let mut regions = Vec::new();
    for (d, e) in st.exits.iter().enumerate() {
        let LaneExit::Branch { when, .. } = *e else { continue };
        // (a branch each host wave takes for itself separates the halves of a console wave)
        if st.wide.contains(&d) && !st.host_wide.contains(&d) && !group
            || st.bools.support(when).iter().all(|a| matches!(a, Atom::Uniform(_)))
        {
            continue; // a wave-wide or uniform branch: all lanes go the same way
        }
        // blocks reachable from the lane branch that do not post-dominate it
        let mut seen = vec![false; n];
        let mut stack: Vec<usize> = succ[d].clone();
        while let Some(b) = stack.pop() {
            if seen[b] || pdom[d][b / 64] >> (b % 64) & 1 == 1 && !(loops && b == d) {
                continue;
            }
            seen[b] = true;
            stack.extend(succ[b].iter().copied());
        }
        regions.push((d, seen));
    }
    Some(regions)
}

/// Pure, deterministic scalar ALU/compare/PC instructions whose results are
/// workgroup-uniform whenever all of their register inputs are workgroup-uniform.
fn is_pure_sop(name: &str) -> bool {
    name.starts_with("s_cmp_")
        || name.starts_with("s_cmpk_")
        || name.starts_with("s_bitcmp")
        || matches!(
            name,
            "s_mov_b32"
                | "s_mov_b64"
                | "s_movk_i32"
                | "s_cmov_b32"
                | "s_cmov_b64"
                | "s_cselect_b32"
                | "s_cselect_b64"
                | "s_brev_b32"
                | "s_brev_b64"
                | "s_not_b32"
                | "s_not_b64"
                | "s_add_u32"
                | "s_add_i32"
                | "s_addk_i32"
                | "s_sub_u32"
                | "s_sub_i32"
                | "s_addc_u32"
                | "s_subb_u32"
                | "s_mul_i32"
                | "s_mulk_i32"
                | "s_mul_hi_u32"
                | "s_mul_hi_i32"
                | "s_flbit_i32_b32"
                | "s_flbit_i32"
                | "s_ff1_i32_b32"
                | "s_ff1_i32_b64"
                | "s_bcnt1_i32_b32"
                | "s_bcnt1_i32_b64"
                | "s_bfe_u32"
                | "s_bfe_i32"
                | "s_and_b32"
                | "s_or_b32"
                | "s_xor_b32"
                | "s_andn2_b32"
                | "s_orn2_b32"
                | "s_nand_b32"
                | "s_nor_b32"
                | "s_xnor_b32"
                | "s_and_b64"
                | "s_or_b64"
                | "s_xor_b64"
                | "s_andn2_b64"
                | "s_orn2_b64"
                | "s_nand_b64"
                | "s_nor_b64"
                | "s_xnor_b64"
                | "s_lshl_b32"
                | "s_lshr_b32"
                | "s_ashr_i32"
                | "s_lshl_b64"
                | "s_lshr_b64"
                | "s_ashr_i64"
                | "s_lshl1_add_u32"
                | "s_lshl2_add_u32"
                | "s_lshl3_add_u32"
                | "s_lshl4_add_u32"
                | "s_min_u32"
                | "s_max_u32"
                | "s_min_i32"
                | "s_max_i32"
                | "s_abs_i32"
                | "s_bitset0_b32"
                | "s_bitset1_b32"
                | "s_bfm_b32"
                | "s_sext_i32_i8"
                | "s_sext_i32_i16"
                | "s_pack_ll_b32_b16"
                | "s_pack_lh_b32_b16"
                | "s_pack_hh_b32_b16"
                | "s_getpc_b64"
        )
}

/// Whether descriptor source `src` is known to be immutable (CBV, SRV, or code)
/// so SMEM loads from it cannot observe unsynchronized UAV writes from this dispatch.
fn source_is_readonly(
    src: &Source,
    native: &NativeProgram,
    scalar: &HashMap<Site, crate::resource::Address>,
) -> bool {
    match src {
        Source::Built { address, .. } => {
            if address.param == CODE {
                return true;
            }
            let Some(rp) = native.layout.get(address.param) else {
                return false;
            };
            rp.root == RootType::Descriptor
                && native
                    .used
                    .iter()
                    .find(|u| u.user_data == rp.user_data)
                    .is_some_and(|u| matches!(u.kind, ResourceType::Cbv | ResourceType::Srv))
        }
        Source::Loaded { load, first } => {
            let Some(a) = scalar.get(load) else {
                return false;
            };
            let Some(rp) = native.layout.get(a.param) else {
                return false;
            };
            if rp.root != RootType::Table {
                return false;
            }
            let dword = (a.offset / 4) + u32::from(*first);
            native
                .used
                .iter()
                .filter(|u| {
                    u.root == RootType::Table
                        && u.user_data == rp.user_data
                        && u.table_offset_dwords <= dword
                })
                .max_by_key(|u| u.table_offset_dwords)
                .is_some_and(|u| matches!(u.kind, ResourceType::Cbv | ResourceType::Srv))
        }
        _ => false,
    }
}

/// Per IR block: whether every thread of the entire compute thread group is
/// guaranteed to reach the block in lockstep (no workgroup-divergent branch,
/// no loop abort early-exit, and no partial-group early return separates it
/// from entry). Safe for hardware `GroupMemoryBarrierWithGroupSync` (`BAR.SYNC`)
/// even when the program uses per-console-wave pair meetings elsewhere.
pub(in crate::emit) fn group_uniform_blocks(
    p: &Program,
    st: &Structured,
    native: &NativeProgram,
    res: &Resources,
    writes_uavs: bool,
    counted_early_ret: bool,
) -> Option<Vec<bool>> {
    let StageIo::Cs(cs) = native.io else {
        return None;
    };
    let n = st.exits.len().min(p.blocks.len());
    if counted_early_ret {
        return Some(vec![false; n]);
    }
    let (succ, pdom) = post_dominators(st)?;
    // If any loop is closed by an unconditional Jump back-edge, a thread can
    // hit the iteration limit and early-return via `abort_block`.
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut rpo = vec![usize::MAX; p.blocks.len()];
    for (idx, &b) in order.iter().enumerate() {
        rpo[b] = idx;
    }
    let cut_short = st.exits.iter().enumerate().any(|(b, e)| {
        matches!(*e, LaneExit::Jump(t) if rpo.get(b).copied().unwrap_or(usize::MAX) != usize::MAX
            && rpo.get(t).copied().unwrap_or(usize::MAX) <= rpo[b])
    });
    if cut_short {
        return Some(vec![false; n]);
    }

    // Only user SGPRs and enabled SV_GroupID.x/y/z SGPRs are workgroup-uniform
    // at compute entry (`info` holds wave/TG metadata and `scratch_wave_offset`
    // varies per wave).
    let (ids, _info) = cs.system_sgprs();
    let uniform_sgpr_end = ids
        .into_iter()
        .flatten()
        .map(|s| s + 1)
        .max()
        .unwrap_or(0)
        .max(cs.user_sgprs());

    let mut max_val = 0usize;
    let bump = |max_val: &mut usize, v: Value| {
        *max_val = (*max_val).max(v.0 as usize + 1);
    };
    for &(_, v) in &p.inputs {
        bump(&mut max_val, v);
    }
    for blk in &p.blocks[..n] {
        for phi in &blk.phis {
            bump(&mut max_val, phi.value);
            for &a in &phi.args {
                bump(&mut max_val, a);
            }
        }
        for inst in &blk.insts {
            for &(_, v) in inst.reads.iter().chain(&inst.writes) {
                bump(&mut max_val, v);
            }
        }
    }
    for &v in st
        .masks
        .keys()
        .chain(st.highs.keys())
        .chain(st.scc_some.keys())
        .chain(st.active.iter())
    {
        bump(&mut max_val, v);
    }

    let mut divergent = vec![false; max_val];
    for &(reg, v) in &p.inputs {
        if !matches!(reg, Reg::S(k) if k < uniform_sgpr_end) {
            divergent[v.0 as usize] = true;
        }
    }
    for &v in st
        .masks
        .keys()
        .chain(st.highs.keys())
        .chain(st.scc_some.keys())
        .chain(st.active.iter())
    {
        divergent[v.0 as usize] = true;
    }

    let scalar_map: HashMap<Site, crate::resource::Address> =
        res.scalar.iter().copied().collect();
    let desc_map: HashMap<Site, &Source> = res
        .descriptors
        .iter()
        .filter(|d| d.role == Role::Resource)
        .map(|d| (d.site, &d.source))
        .collect();
    let mut smem_readonly: HashSet<Site> = HashSet::new();
    for (b, blk) in p.blocks[..n].iter().enumerate() {
        for (i, inst) in blk.insts.iter().enumerate() {
            if !matches!(inst.fields, Fields::Smem { .. }) {
                continue;
            }
            let name = inst.name();
            let site = (b, i);
            let ok = if name.starts_with("s_load_dword") {
                if !writes_uavs {
                    true
                } else if let Some(&addr) = scalar_map.get(&site) {
                    if addr.param == CODE {
                        true
                    } else if addr.param == MEMORY {
                        false
                    } else if let Some(rp) = native.layout.get(addr.param) {
                        match rp.root {
                            RootType::Table | RootType::ResourceHeap | RootType::SamplerHeap => {
                                true
                            }
                            RootType::Descriptor => native
                                .used
                                .iter()
                                .find(|u| u.user_data == rp.user_data)
                                .is_some_and(|u| {
                                    matches!(u.kind, ResourceType::Cbv | ResourceType::Srv)
                                }),
                            _ => false,
                        }
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else if name.starts_with("s_buffer_load_dword") {
                !writes_uavs
                    || desc_map
                        .get(&site)
                        .is_some_and(|src| source_is_readonly(src, native, &scalar_map))
            } else {
                false
            };
            if ok {
                smem_readonly.insert(site);
            }
        }
    }

    let is_special_reg = |r: Reg| {
        matches!(
            r,
            Reg::V(_)
                | Reg::S(crate::ir::VCC)
                | Reg::S(107)
                | Reg::S(crate::ir::M0)
                | Reg::S(crate::ir::EXEC)
                | Reg::S(127)
        )
    };

    let mut group_uniform = vec![true; n];
    let mut branch_divergent = vec![false; n];
    let mut changed = true;
    while changed {
        changed = false;
        for (b, blk) in p.blocks[..n].iter().enumerate() {
            for phi in &blk.phis {
                if divergent[phi.value.0 as usize] {
                    continue;
                }
                if is_special_reg(phi.reg)
                    || phi.args.iter().any(|a| divergent[a.0 as usize])
                {
                    divergent[phi.value.0 as usize] = true;
                    changed = true;
                }
            }
            for (i, inst) in blk.insts.iter().enumerate() {
                let op_uniform = match &inst.fields {
                    Fields::Sop { .. } => is_pure_sop(inst.name()),
                    Fields::Smem { .. } => smem_readonly.contains(&(b, i)),
                    _ => false,
                };
                let reads_div = !op_uniform
                    || inst.reads.iter().any(|&(_, v)| divergent[v.0 as usize]);
                for &(reg, v) in &inst.writes {
                    if !divergent[v.0 as usize] && (reads_div || is_special_reg(reg)) {
                        divergent[v.0 as usize] = true;
                        changed = true;
                    }
                }
            }
        }
        for (d, e) in st.exits[..n].iter().enumerate() {
            if branch_divergent[d] {
                continue;
            }
            let LaneExit::Branch { when, .. } = *e else {
                continue;
            };
            let uniform_cond = !st.wide.contains(&d)
                && !st.host_wide.contains(&d)
                && st
                    .bools
                    .support(when)
                    .iter()
                    .all(|a| matches!(a, Atom::Uniform(v) if !divergent[v.0 as usize]));
            if uniform_cond {
                continue;
            }
            branch_divergent[d] = true;
            // All blocks reachable from `d` that do not post-dominate `d`
            // (including `d` itself if `d` lies on a cycle from `d`).
            let mut region = vec![false; n];
            let mut stack: Vec<usize> = succ[d].clone();
            while let Some(b) = stack.pop() {
                if region[b] || (pdom[d][b / 64] >> (b % 64) & 1 == 1 && b != d) {
                    continue;
                }
                region[b] = true;
                if group_uniform[b] {
                    group_uniform[b] = false;
                    changed = true;
                }
                stack.extend(succ[b].iter().copied());
            }
            // Any phi inside `region` or at a reconvergence join point reached
            // from `d` or `region` merges values from divergent paths.
            let mut mark_phis = |b: usize| {
                for phi in &p.blocks[b].phis {
                    if !divergent[phi.value.0 as usize] {
                        divergent[phi.value.0 as usize] = true;
                        changed = true;
                    }
                }
            };
            for &t in &succ[d] {
                mark_phis(t);
            }
            for (b, &in_reg) in region.iter().enumerate() {
                if in_reg {
                    mark_phis(b);
                    for &t in &succ[b] {
                        mark_phis(t);
                    }
                }
            }
        }
    }
    Some(group_uniform)
}

/// LDS accesses (block, instruction) whose order against the other lanes of their console wave
/// does not count, and of those the reads that may see an LDS atomic of another lane
/// ([`with_pair_meetings`] only).
#[derive(Default)]
pub(in crate::emit) struct LdsOrder {
    /// No plain write (`ds_write*`) can stand between them and another access without a group
    /// barrier (`s_barrier`) between: they need no meeting of the host waves.
    pub(in crate::emit) unordered: HashSet<(usize, usize)>,
    /// Of `unordered`, the reads near an LDS atomic: the two halves of a console wave may see
    /// different values there (`lane_uniform` does not take them as alike).
    pub(in crate::emit) unstable: HashSet<(usize, usize)>,
    /// LDS atomics in a loop that no plain LDS write or read leads into or stands in: they get
    /// no meeting of the host waves (`loop_atomics_on`).
    pub(in crate::emit) looped: HashSet<(usize, usize)>,
}

/// [`LdsOrder`] of `p`: the program cut at its `s_barrier`s into pieces joined by the edges
/// between blocks; an access is ordered when a plain write stands in a piece it can reach or
/// be reached from (or it is a plain write that can reach itself or another access).
pub(in crate::emit) fn lds_order(p: &crate::ir::Program, st: &Structured) -> LdsOrder {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Read,
        Write,
        Atomic,
    }
    let n = st.exits.len().min(p.blocks.len());
    let mut first = vec![0usize; n + 1];
    for b in 0..n {
        let barriers = p.blocks[b].insts.iter().filter(|i| i.name() == "s_barrier").count();
        first[b + 1] = first[b] + barriers + 1;
    }
    let pieces = first[n];
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); pieces];
    let mut accesses: Vec<Vec<(usize, usize, Kind)>> = vec![Vec::new(); pieces];
    for b in 0..n {
        let mut k = first[b];
        for (i, inst) in p.blocks[b].insts.iter().enumerate() {
            let name = inst.name();
            if name == "s_barrier" {
                k += 1;
                continue;
            }
            if !matches!(inst.fields, Fields::Ds { gds: false, .. }) || name.starts_with("ds_swizzle") || name.contains("permute") {
                continue;
            }
            let kind = if name.starts_with("ds_read") {
                Kind::Read
            } else if name.starts_with("ds_write") {
                Kind::Write
            } else {
                Kind::Atomic
            };
            accesses[k].push((b, i, kind));
        }
        let last = first[b + 1] - 1;
        let to: Vec<usize> = match st.exits[b] {
            LaneExit::Jump(t) => vec![t],
            LaneExit::Branch { taken, not_taken, .. } => vec![taken, not_taken],
            LaneExit::End => Vec::new(),
            LaneExit::Indirect => return LdsOrder::default(),
        };
        succ[last].extend(to.into_iter().filter(|&t| t < n).map(|t| first[t]));
    }
    let mut pred: Vec<Vec<usize>> = vec![Vec::new(); pieces];
    for (a, s) in succ.iter().enumerate() {
        for &t in s {
            pred[t].push(a);
        }
    }
    let reach = |edges: &Vec<Vec<usize>>, from: usize| -> Vec<bool> {
        let mut seen = vec![false; pieces];
        let mut stack = edges[from].clone();
        while let Some(x) = stack.pop() {
            if !seen[x] {
                seen[x] = true;
                stack.extend(edges[x].iter().copied());
            }
        }
        seen
    };
    let mut out = LdsOrder::default();
    for k in 0..pieces {
        if accesses[k].is_empty() {
            continue;
        }
        let (fwd, bwd) = (reach(&succ, k), reach(&pred, k));
        let near: Vec<&(usize, usize, Kind)> = (0..pieces)
            .filter(|&x| x == k || fwd[x] || bwd[x])
            .flat_map(|x| accesses[x].iter())
            .collect();
        let writes = near.iter().any(|a| a.2 == Kind::Write);
        let atomics = near.iter().any(|a| a.2 == Kind::Atomic);
        if fwd[k] && (0..pieces).filter(|&x| x == k || bwd[x]).flat_map(|x| accesses[x].iter()).all(|a| a.2 == Kind::Atomic) {
            out.looped.extend(accesses[k].iter().map(|a| (a.0, a.1)));
        }
        for &(b, i, kind) in &accesses[k] {
            let ordered = match kind {
                Kind::Read | Kind::Atomic => writes,
                Kind::Write => fwd[k] || near.iter().any(|a| (a.0, a.1) != (b, i)),
            };
            if !ordered {
                out.unordered.insert((b, i));
                if kind == Kind::Read && atomics {
                    out.unstable.insert((b, i));
                }
            }
        }
    }
    out
}

/// Forward 2-bit CFG dataflow (`READ = 1`, `WRITE = 2`) over `p` and `st`
/// finding eligible `split_lds` accesses that need no preceding `meet()`
/// because no conflicting LDS access can have executed since entry, a waiting
/// `s_barrier`, or an earlier meeting.
pub(in crate::emit) fn lds_no_meet(
    p: &crate::ir::Program,
    st: &Structured,
    lds_meet: Option<&(Vec<bool>, Vec<(bool, bool)>)>,
    lds_unordered: &HashSet<(usize, usize)>,
    lds_looped: &HashSet<(usize, usize)>,
    no_barrier: &HashSet<usize>,
    fence_only: &HashSet<usize>,
    group_sync_mode: u8,
) -> HashSet<(usize, usize)> {
    const READ: u8 = 1;
    const WRITE: u8 = 2;
    let n = st.exits.len().min(p.blocks.len());
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (b, e) in st.exits[..n].iter().enumerate() {
        match *e {
            LaneExit::Jump(t) if t < n => succ[b].push(t),
            LaneExit::Branch { taken, not_taken, .. } => {
                if taken < n {
                    succ[b].push(taken);
                }
                if not_taken < n {
                    succ[b].push(not_taken);
                }
            }
            LaneExit::End | LaneExit::Jump(_) => {}
            LaneExit::Indirect => return HashSet::new(),
        }
    }
    let waits = |b: usize| -> bool {
        !no_barrier.contains(&b)
            && match group_sync_mode {
                0 => false,
                1 => !fence_only.contains(&b),
                _ => true,
            }
    };
    let transfer = |b: usize, mut state: u8, mut record: Option<&mut HashSet<(usize, usize)>>| -> u8 {
        if lds_meet.is_some_and(|(_, m)| m[b].0) {
            state = 0;
        }
        let in_all = lds_meet.is_none_or(|(all, _)| all[b]);
        for (i, inst) in p.blocks[b].insts.iter().enumerate() {
            let name = inst.name();
            if name == "s_barrier" {
                if waits(b) {
                    state = 0;
                }
                continue;
            }
            if !matches!(inst.fields, Fields::Ds { .. })
                || name.starts_with("ds_swizzle")
                || name.contains("permute")
            {
                continue;
            }
            let is_read = name.starts_with("ds_read");
            let is_write = name.starts_with("ds_write");
            let eligible = in_all
                && !lds_unordered.contains(&(b, i))
                && !lds_looped.contains(&(b, i));
            if eligible {
                if is_read {
                    let need = (state & WRITE) != 0;
                    if !need && let Some(out) = record.as_deref_mut() {
                        out.insert((b, i));
                    }
                    state = READ;
                } else if is_write {
                    let need = state != 0;
                    if !need && let Some(out) = record.as_deref_mut() {
                        out.insert((b, i));
                    }
                    state = WRITE;
                } else {
                    let need = state != 0;
                    if !need && let Some(out) = record.as_deref_mut() {
                        out.insert((b, i));
                    }
                    state = READ | WRITE;
                }
            } else {
                state |= if is_read {
                    READ
                } else if is_write {
                    WRITE
                } else {
                    READ | WRITE
                };
            }
        }
        if lds_meet.is_some_and(|(_, m)| m[b].1) {
            state = 0;
        }
        state
    };
    let mut in_state = vec![0u8; n];
    let mut changed = true;
    while changed {
        changed = false;
        for b in 0..n {
            let out = transfer(b, in_state[b], None);
            for &t in &succ[b] {
                let merged = in_state[t] | out;
                if merged != in_state[t] {
                    in_state[t] = merged;
                    changed = true;
                }
            }
        }
    }
    let mut skip = HashSet::new();
    for b in 0..n {
        transfer(b, in_state[b], Some(&mut skip));
    }
    skip
}

/// Per IR block, whether the host waves meet at its start and before its exit
/// around lane-branch regions that contain ordered LDS accesses.
pub(in crate::emit) fn lds_meetings(
    p: &crate::ir::Program,
    st: &Structured,
    all: &[bool],
    unordered: &HashSet<(usize, usize)>,
) -> Option<Vec<(bool, bool)>> {
    let n = st.exits.len();
    let succ = |b: usize| -> Vec<usize> {
        match st.exits[b] {
            LaneExit::Jump(t) => vec![t],
            LaneExit::Branch { taken, not_taken, .. } => vec![taken, not_taken],
            LaneExit::End | LaneExit::Indirect => Vec::new(),
        }
    };
    let mut region: Vec<usize> = (0..n).collect();
    fn find(region: &mut [usize], mut b: usize) -> usize {
        while region[b] != b {
            region[b] = region[region[b]];
            b = region[b];
        }
        b
    }
    for b in 0..n {
        for t in succ(b) {
            if !all[b] && !all[t] {
                let (x, y) = (find(&mut region, b), find(&mut region, t));
                region[x] = y;
            }
        }
    }
    let mut reads = vec![false; n];
    let mut writes = vec![false; n];
    for (b, block) in p.blocks.iter().enumerate().take(n) {
        if all[b] {
            continue;
        }
        let r = find(&mut region, b);
        for (k, i) in block.insts.iter().enumerate() {
            let name = i.name();
            if !matches!(i.fields, Fields::Ds { .. }) || name.starts_with("ds_swizzle") || name.contains("permute") {
                continue;
            }
            if unordered.contains(&(b, k)) {
                continue;
            }
            if name.starts_with("ds_read") {
                reads[r] = true;
            } else {
                writes[r] = true;
            }
        }
    }
    if (0..n).any(|r| reads[r] && writes[r]) {
        return None;
    }
    let mut meet = vec![(false, false); n];
    for b in 0..n {
        for t in succ(b) {
            if all[b] && !all[t] {
                let r = find(&mut region, t);
                meet[b].1 |= reads[r] || writes[r];
            } else if !all[b] && all[t] {
                let r = find(&mut region, b);
                meet[t].0 |= reads[r] || writes[r];
            }
        }
    }
    Some(meet)
}

/// The per-lane branches (by block) whose regions hold a block of `needs` (blocks where two
/// host waves must meet, [`take_needs`]): the ones to take wave-wide
/// ([`crate::structure::structure_wide`]) so that every lane runs those blocks. None if one
/// of them is a branch whose wave-wide meaning is not known ([`Structured::wave_any`]).
pub(in crate::emit) fn branches_around(st: &Structured, needs: &[usize]) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    for (d, region) in lane_regions(st)? {
        if needs.iter().any(|&b| region.get(b).copied().unwrap_or(false)) {
            st.wave_any.get(d).copied().flatten()?;
            out.push(d);
        }
    }
    Some(out)
}

pub(super) fn lower_options(
    parts: &Parts,
    counted: bool,
    enabled: bool,
    guards: bool,
) -> Result<Lowered, ShaderError> {
    let (st, resources, adjusted);
    let parts = if counted && super::super::rt_waves_on() {
        st = crate::structure::structure_entry(parts.p, &parts.st.wide, &parts.st.host_wide, true)?;
        resources =
            crate::resource::track(parts.p, &parts.native.layout, parts.native.stage, Some(&st))?;
        adjusted = Parts {
            st: &st,
            res: &resources,
            ..parts.clone()
        };
        &adjusted
    } else {
        parts
    };
    let mut bad = HashMap::new();
    loop {
        let mut lower = Lower::new(parts, &bad);
        lower.uint_images = enabled;
        lower.buffer_load_guards = guards;
        match lower.run(counted) {
            Ok(l) => return Ok(l),
            Err(Stop::Retry(v, why)) => {
                if bad.insert(v, why).is_some() {
                    return Err(ShaderError::Unsupported {
                        offset: 0,
                        what: "a phi that does not settle",
                    });
                }
            }
            Err(Stop::Fail(e)) => return Err(e),
        }
    }
}

impl Lower<'_> {
    pub(super) fn dispatch_entry(&mut self, counted: bool) {
        if !counted {
            return;
        }
        let width = self.s.threads.expect("compute thread count")[0];
        let limit = self.host_word(
            RootType::Other(super::super::USER_DISPATCH_THREADS_X),
            0,
            width,
        );
        let Val::I32(group) = self.compute_id("groupId.i32", 94, 0) else {
            unreachable!()
        };
        let Val::I32(thread) = self.thread_id(0) else {
            unreachable!()
        };
        // Obtaining the logical thread id may initialize the host waves' group counter.
        let entry = self.s.entry;
        let width = self.s.m.i32(width);
        let first = self.s.m.bin(entry, Bin::Mul, group, width);
        let x = self.s.m.bin(entry, Bin::Add, first, thread);
        let zero = self.s.m.i32(0);
        let all = self.s.m.cmp(entry, pred::EQ, limit, zero);
        let inside = self.s.m.cmp(entry, pred::IULT, x, limit);
        let runs = self.s.m.bin(entry, Bin::Or, all, inside);
        if super::super::rt_waves_on() {
            // Preserve the initial guest mask, including numeric reads and save/restore.
            // Early returns would also prevent explicit EXEC writes from reactivating lanes.
            self.dispatch_mask = Some(runs);
        } else {
            let (body, done) = (self.s.m.new_block(), self.s.m.new_block());
            self.s.m.terminate(entry, Term::CondBr(runs, body, done));
            self.s.m.terminate(done, Term::Ret);
            self.s.entry = body;
        }
    }
}
