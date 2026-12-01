//! Loops whose trip count the program fixes ([`constant_trip`]): exempt from
//! the stage's iteration cap (`Lower::loop_cap`), which is there for loops
//! whose count comes from data, while [`fixed_trips`] is on (VIctory-NVIDIA
//! 1d536280, 04ad9975). A child module of `lower.rs`, which is near the
//! policy's size cap, so it shares the emitter's state.

use std::collections::{HashMap, HashSet};

use crate::gfx10::{Fields, Operand};
use crate::ir::{Exit, Inst, Program, Reg, VCC, Value};

/// The most iterations a loop of constant trip count runs uncapped; one
/// that runs longer keeps the stage's cap.
pub(super) const TRIP_CEILING: u32 = 1 << 16;

#[cfg(test)]
thread_local! {
    /// [`fixed_trips`] for the tests of one thread.
    pub(super) static FIXED_TRIPS_FOR_TESTS: std::cell::Cell<Option<bool>> =
        const { std::cell::Cell::new(None) };
}

/// `LEONIDA_FIXED_TRIPS=1`: a loop whose trip count the program fixes, and
/// that is neither inside another loop nor holds one, runs that count (up to
/// [`TRIP_CEILING`]) instead of being cut at the stage's cap (128 a pixel).
/// The pixel loops that fill the environment BRDF table run 256 and 512
/// iterations and were cut at 128. Off by default: it raises a pixel loop's
/// limit up to 512 times, the higher caps tried before lost the card, and it
/// has not been run on a GPU. A fixed loop can still leave early on data
/// (a `break`) on the console and run its whole count here. Part of the
/// translation: the shader cache keys on it (`leonida-gpu`'s `KEYED`).
pub(super) fn fixed_trips() -> bool {
    #[cfg(test)]
    if let Some(on) = FIXED_TRIPS_FOR_TESTS.with(std::cell::Cell::get) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LEONIDA_FIXED_TRIPS").is_ok_and(|v| v.trim() == "1"))
}

/// Where each value is written: (block, instruction), or a phi (block,
/// `None`).
pub(super) type Defs = HashMap<Value, (usize, Option<usize>)>;

pub(super) fn defs(p: &Program) -> Defs {
    let mut d = Defs::new();
    for (b, block) in p.blocks.iter().enumerate() {
        for phi in &block.phis {
            d.insert(phi.value, (b, None));
        }
        for (i, inst) in block.insts.iter().enumerate() {
            for &(_, v) in &inst.writes {
                d.insert(v, (b, Some(i)));
            }
        }
    }
    d
}

impl super::Lower<'_> {
    /// Loop headers' constant trip counts (`Lower::trips`) while
    /// [`fixed_trips`] is on: loops of one back edge that hold no other loop
    /// and sit in none. A loop bounded by data starts its count again on
    /// every entry, so nested with a fixed loop either way round it runs to
    /// its cap on every pass of the other: the fixed count would multiply
    /// that cap.
    pub(super) fn find_trips(&mut self) {
        let mut headers: Vec<usize> = self.counters.keys().copied().collect();
        headers.sort_unstable();
        if fixed_trips() && !headers.is_empty() {
            let p = self.x.p;
            let defs = defs(p);
            let edges: Vec<_> = headers.iter().map(|&h| self.loop_edges(h)).collect();
            let bodies: Vec<_> = headers
                .iter()
                .zip(&edges)
                .map(|(&h, (back, _))| self.loop_body(h, back))
                .collect();
            for (i, (&h, (back, entries))) in headers.iter().zip(&edges).enumerate() {
                let alone = headers
                    .iter()
                    .enumerate()
                    .all(|(j, &g)| i == j || !(bodies[i].contains(&g) || bodies[j].contains(&h)));
                if alone
                    && let [latch] = back[..]
                    && let Some(n) = constant_trip(p, &defs, h, latch, entries)
                {
                    self.trips.insert(h, n);
                }
            }
        }
        #[cfg(test)]
        for &h in &headers {
            self.loop_caps.push(self.loop_cap(h));
        }
    }

    /// Loop `h`'s reachable predecessors: (back edges, entries).
    fn loop_edges(&self, h: usize) -> (Vec<usize>, Vec<usize>) {
        self.x.p.blocks[h]
            .preds
            .iter()
            .copied()
            .filter(|&q| self.block[q].is_some())
            .partition(|&q| self.rpo[h] <= self.rpo[q])
    }

    /// Loop `h`'s blocks: `h` and those that reach one of its back edges
    /// (`back`) without passing `h`.
    fn loop_body(&self, h: usize, back: &[usize]) -> HashSet<usize> {
        let mut body = HashSet::from([h]);
        let mut todo = back.to_vec();
        while let Some(q) = todo.pop() {
            if body.insert(q) {
                let preds = self.x.p.blocks[q].preds.iter().copied();
                todo.extend(preds.filter(|&r| self.block[r].is_some()));
            }
        }
        body
    }
}

/// The iterations loop `h` runs, per entry, where the program fixes them:
/// one back edge, from `latch`, an `s_cbranch_scc0/1` on an SGPR counter's
/// `s_cmp(k)_*` with a constant; the counter is a phi of `h` that enters as
/// the same constant from every other predecessor (`entries`) and comes back
/// as itself plus constants (`s_add`/`s_sub` `_i32`/`_u32`, `s_addk_i32`).
/// The count is what those constants give, if it is at most
/// [`TRIP_CEILING`]. Constants are inline ones, literals, SOPK immediates
/// and SGPRs an `s_mov_b32`/`s_movk_i32` of one wrote. Not covered: counters
/// in VGPRs, loops of more than one back edge, bounds or starts read from
/// memory or user data (those keep the cap).
pub(super) fn constant_trip(
    p: &Program,
    defs: &Defs,
    h: usize,
    latch: usize,
    entries: &[usize],
) -> Option<u32> {
    let Exit::Branch { taken, not_taken } = p.blocks[latch].exit else {
        return None;
    };
    let branch = p.blocks[latch].insts.last()?;
    let on_set = match branch.name() {
        "s_cbranch_scc1" => true,
        "s_cbranch_scc0" => false,
        _ => return None,
    };
    // Whether the back edge is taken when SCC is `scc`.
    let back = |scc: bool| {
        if scc == on_set {
            taken == h
        } else {
            not_taken == h
        }
    };
    if (taken == h) == (not_taken == h) {
        return None;
    }
    let cmp = def_inst(p, defs, branch.read(Reg::Scc)?)?;
    let name = cmp.name();
    let (op, counter, bound) = if let Some(op) = name.strip_prefix("s_cmpk_") {
        let Fields::Sop {
            src,
            imm: Some(imm),
            ..
        } = &cmp.fields
        else {
            return None;
        };
        let bound = if op.ends_with("_i32") {
            i32::from(*imm as i16) as u32
        } else {
            u32::from(*imm)
        };
        (op, scalar(cmp, src.first()?)?, bound)
    } else {
        let op = name.strip_prefix("s_cmp_")?;
        let Fields::Sop { src, .. } = &cmp.fields else {
            return None;
        };
        let (a, b) = (src.first()?, src.get(1)?);
        // The counter on either side: a constant first operand compares
        // the other way round.
        match (constant(p, defs, cmp, a), constant(p, defs, cmp, b)) {
            (None, Some(k)) => (op, scalar(cmp, a)?, k),
            (Some(k), None) => (swapped(op)?, scalar(cmp, b)?, k),
            _ => return None,
        }
    };
    let signed = op.ends_with("_i32");
    if !signed && !op.ends_with("_u32") {
        return None;
    }
    let test = |x: u32| -> Option<bool> {
        let (sx, sk) = (x as i32, bound as i32);
        Some(match &op[..2] {
            "eq" => x == bound,
            "lg" => x != bound,
            "gt" if signed => sx > sk,
            "ge" if signed => sx >= sk,
            "lt" if signed => sx < sk,
            "le" if signed => sx <= sk,
            "gt" => x > bound,
            "ge" => x >= bound,
            "lt" => x < bound,
            "le" => x <= bound,
            _ => return None,
        })
    };
    let (phi, tested) = offset(p, defs, counter)?;
    let (hb, None) = defs.get(&phi).copied()? else {
        return None;
    };
    if hb != h {
        return None;
    }
    let ph = p.blocks[h].phis.iter().find(|f| f.value == phi)?;
    if !matches!(ph.reg, Reg::S(c) if c < VCC) {
        return None;
    }
    let mut start = None;
    let mut step = None;
    for (&q, &arg) in p.blocks[h].preds.iter().zip(&ph.args) {
        if q == latch {
            let (from, k) = offset(p, defs, arg)?;
            (from == phi && k != 0).then_some(())?;
            step = Some(k);
        } else if entries.contains(&q) {
            let k = value_constant(p, defs, arg)?;
            if start.is_some_and(|s| s != k) {
                return None;
            }
            start = Some(k);
        }
    }
    let (mut x, step) = (start?, step?);
    for n in 1..=TRIP_CEILING {
        if !back(test(x.wrapping_add(tested))?) {
            return Some(n);
        }
        x = x.wrapping_add(step);
    }
    None
}

fn def_inst<'p>(p: &'p Program, defs: &Defs, v: Value) -> Option<&'p Inst> {
    let (b, Some(i)) = defs.get(&v).copied()? else {
        return None;
    };
    p.blocks[b].insts.get(i)
}

/// The value an SGPR operand holds where `inst` reads it.
fn scalar(inst: &Inst, o: &Operand) -> Option<Value> {
    match *o {
        Operand::Scalar { code, dwords: 1 } if code < VCC => inst.read(Reg::S(code)),
        _ => None,
    }
}

/// A compare with its operands swapped: `k < x` is `x > k`.
fn swapped(op: &str) -> Option<&'static str> {
    Some(match op {
        "eq_i32" => "eq_i32",
        "eq_u32" => "eq_u32",
        "lg_i32" => "lg_i32",
        "lg_u32" => "lg_u32",
        "gt_i32" => "lt_i32",
        "ge_i32" => "le_i32",
        "lt_i32" => "gt_i32",
        "le_i32" => "ge_i32",
        "gt_u32" => "lt_u32",
        "ge_u32" => "le_u32",
        "lt_u32" => "gt_u32",
        "le_u32" => "ge_u32",
        _ => return None,
    })
}

/// An operand of `inst` the program fixes.
fn constant(p: &Program, defs: &Defs, inst: &Inst, o: &Operand) -> Option<u32> {
    match *o {
        Operand::Const(c @ 128..=208) => crate::resource::inline(c),
        Operand::Literal(k) => Some(k),
        _ => value_constant(p, defs, scalar(inst, o)?),
    }
}

/// A value an `s_mov_b32` of a constant or an `s_movk_i32` wrote.
fn value_constant(p: &Program, defs: &Defs, v: Value) -> Option<u32> {
    let inst = def_inst(p, defs, v)?;
    let Fields::Sop { src, imm, .. } = &inst.fields else {
        return None;
    };
    match inst.name() {
        "s_movk_i32" => Some(i32::from((*imm)? as i16) as u32),
        "s_mov_b32" => match *src.first()? {
            Operand::Const(c @ 128..=208) => crate::resource::inline(c),
            Operand::Literal(k) => Some(k),
            _ => None,
        },
        _ => None,
    }
}

/// `v` as a phi plus a constant, through adds and subtracts of constants.
fn offset(p: &Program, defs: &Defs, v: Value) -> Option<(Value, u32)> {
    let mut v = v;
    let mut sum = 0u32;
    // (a chain no longer than the program)
    for _ in 0..=p.blocks.iter().map(|b| b.insts.len()).sum::<usize>() {
        let Some(inst) = def_inst(p, defs, v) else {
            return matches!(defs.get(&v), Some((_, None))).then_some((v, sum));
        };
        let Fields::Sop { src, imm, .. } = &inst.fields else {
            return None;
        };
        let name = inst.name();
        let (from, k) = match name {
            "s_addk_i32" => {
                let Fields::Sop { dst: Some(d), .. } = &inst.fields else {
                    return None;
                };
                (scalar(inst, d)?, i32::from((*imm)? as i16) as u32)
            }
            "s_add_i32" | "s_add_u32" | "s_sub_i32" | "s_sub_u32" => {
                let (a, b) = (src.first()?, src.get(1)?);
                let sub = name.starts_with("s_sub");
                match (constant(p, defs, inst, a), constant(p, defs, inst, b)) {
                    (None, Some(k)) => (scalar(inst, a)?, if sub { k.wrapping_neg() } else { k }),
                    (Some(k), None) if !sub => (scalar(inst, b)?, k),
                    _ => return None,
                }
            }
            _ => return None,
        };
        sum = sum.wrapping_add(k);
        v = from;
    }
    None
}
