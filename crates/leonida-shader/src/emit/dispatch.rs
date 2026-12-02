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

/// [`lane_regions`]; with `group`, the wave-wide branches too ([`all_lane_blocks_of`]).
/// With console waves meeting on their own ([`with_pair_meetings`]), a branch that closes a
/// loop (the code leads back to it) is in its own region: a lane that left the loop does not
/// run it again. (Not yet for the other programs: their translations stay as they were.)
fn lane_regions_of(st: &Structured, group: bool) -> Option<Vec<(usize, Vec<bool>)>> {
    let loops = PAIR_MEETINGS.get();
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
    // post-dominators (bitsets; a virtual exit after every End)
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
    if dual_lane::TRY_DUAL_LANE.get()
        && !counted
        && let Some(lowered) = dual_lane::try_lower(parts, guards)?
    {
        return Ok(lowered);
    }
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
