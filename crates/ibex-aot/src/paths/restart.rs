//! @ref LLP 0037.000.000#4 — a root owns an unpublished fuel balance.
//! Only a path with no committed effects may return to the original call.
//! Child calls share its flag, including paths which return through a join.
use super::*;

// Guest callees set the flag at their actual effect. Native calls set
// it only on success. The checked summary applies to the other operations
// because a failing helper has already taken the before-operation exit.
pub(super) fn commits(inst: &Inst) -> bool {
    let (_, e) = crate::program::Effects::of(inst);
    e.writes != 0 || e.allocates || e.collects || e.publishes
}

impl Builder<'_> {
    pub(super) fn may_defer(&self, site: &CallSite) -> bool {
        site.lookup.is_some_and(|(atom, _)| {
            self.ctx.view.string_to_rust(atom.into()).as_deref() == Some("fill")
        })
    }

    pub(super) fn native_trial(
        &self,
        site: &CallSite,
        id: u32,
        receiver: &str,
        values: &str,
        fallback: &str,
    ) -> String {
        let n = site.args.len();
        // Call only the exact live native function. DataView stores
        // resolve a writable buffer and finish all checks before writing.
        let kind = match (id, n) {
            (434..=441, 2..=3) => Some(("ibex_try_call_dataview_fast", true)),
            (211 | 213 | 222, 1) => Some(("ibex_try_call_native_fast", false)),
            (221, 1) => Some(("ibex_try_call_native_fast", true)),
            _ => None,
        };
        if let Some((helper, writes)) = kind {
            let commit = if writes { " *committed=1;" } else { "" };
            let object = if id == 221 {
                format!("(v{}&PTAG_MASK)!=PTAG_OBJECT || ", site.args[0])
            } else {
                String::new()
            };
            return format!(
                "if ({object}!ib4_native_id(c,cv,{id}u) || !{helper}(vm,c,{id}u,{receiver},{values},{n}u,&tmp)) MISS;{commit}"
            );
        }
        if sites::primitive(id, n, true) {
            return format!("if(!ib4_builtin(vm,c,cv,{receiver},{id}u,{values},{n}u,&tmp)) MISS;");
        }
        // Unknown native operations are restricted to the same whitelist
        // as the other logical entries. They may allocate or mutate.
        if sites::changes_array(id, n) {
            let arg = site
                .args
                .first()
                .map_or("ETAG_UNDEFINED".into(), |r| format!("v{r}"));
            format!(
                "if(vm->gc_stress || !ib4_array_change(vm,c,cv,{receiver},{id}u,{arg},&tmp)) MISS; *committed=1;"
            )
        } else {
            format!("if(!{fallback}) MISS; *committed=1;")
        }
    }
}

pub(super) fn compare(op: Op) -> Option<String> {
    let (Op::Eq { dst, a, b } | Op::Neq { dst, a, b }) = op else {
        return None;
    };
    let neg = if matches!(op, Op::Neq { .. }) {
        "!"
    } else {
        ""
    };
    // No ToPrimitive on this arm. Mismatched non-nullish types and
    // symbols go through the ordinary comparison.
    Some(format!("{{ uint64_t a=v{a},b=v{b}; int yes;
        if (a==ETAG_NULL || a==ETAG_UNDEFINED) yes=b==ETAG_NULL || b==ETAG_UNDEFINED;
        else if (b==ETAG_NULL || b==ETAG_UNDEFINED) yes=0;
        else if (a<FIRST_TAG_BITS && b<FIRST_TAG_BITS) yes=u64_to_f64(a)==u64_to_f64(b);
        else if (((a^b)&PTAG_MASK)==0 && ((a&PTAG_MASK)==PTAG_STRING || (a&PTAG_MASK)==PTAG_OBJECT)) yes=ib4_equal(vm,a,b);
        else MISS;
        v{dst}={neg}yes?ETAG_TRUE:ETAG_FALSE; }}"))
}
