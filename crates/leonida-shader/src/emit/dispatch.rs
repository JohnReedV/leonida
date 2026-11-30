//! Dispatch dimensions counted in threads. With R-1 enabled, physically present
//! host lanes can meet and can be reactivated even when their initial guest EXEC is clear.
use super::*;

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
