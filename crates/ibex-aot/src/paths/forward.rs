//! @ref LLP 0037.000.000#3 — a checked producer saves a guest value,
//! never a pointer into the cage. The verification mode repeats the data
//! probe at the consumer, before any dependent effect.
use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Forward {
    reads: BTreeMap<usize, usize>,
    reloads: Vec<crate::program::flow::Reload>,
    saves: BTreeSet<usize>,
    verify: bool,
    pub small: small::Plan,
    pub carry: bool,
    headers: BTreeMap<usize, usize>,
    proven: BTreeMap<usize, usize>,
    integers: BTreeSet<usize>,
}

impl Forward {
    pub fn arguments(&self, i: usize, site: &CallSite) -> RegSet {
        let mut result = RegSet::EMPTY;
        if self.carry
            && let Some(f) = self.small.at(i)
        {
            for (index, &r) in site.args.iter().enumerate() {
                if f.inputs.contains(r) {
                    result.insert(index as u8);
                }
            }
        }
        result
    }
}

impl Builder<'_> {
    pub(super) fn forwarding(
        &self,
        out: &mut String,
        flow: &Flow<'_>,
        entry: usize,
        params: RegSet,
    ) -> Forward {
        let Some(layout) = self.layout.as_ref() else {
            return Forward::default();
        };
        let carry = layout.level >= Level::Carry;
        // @ref LLP 0037.000.000#3 — a static path can carry a literal
        // or a checked arithmetic result. Loads have no sampled type.
        let small = if layout.level >= Level::Integers {
            small::Plan::build(out, flow, entry, self.ctx.feedback, params, carry)
        } else {
            small::Plan::default()
        };
        let reads = if crate::emit::loop_fast::distinct_sites(flow.body()) {
            flow.available_fields(entry, |_| true)
        } else {
            BTreeMap::new()
        };
        let headers = if layout.level >= Level::Headers {
            flow.available_headers(entry)
        } else {
            BTreeMap::new()
        };
        let reloads = if layout.level >= Level::Separated {
            flow.reloads()
                .into_iter()
                .filter(|r| !reads.contains_key(&r.from) && !reads.contains_key(&r.read))
                .collect::<Vec<_>>()
        } else {
            vec![]
        };
        let saves = reads
            .values()
            .copied()
            .chain(reloads.iter().map(|r| r.from))
            .collect::<BTreeSet<_>>();
        for i in &saves {
            writeln!(out, "    uint64_t field_{i}=ETAG_UNDEFINED;").unwrap();
            if layout.level >= Level::Headers {
                writeln!(out, "    int32_t narrow_{i}=0;").unwrap();
            }
        }
        Forward {
            small,
            carry,
            headers,
            proven: BTreeMap::new(),
            integers: BTreeSet::new(),
            reads,
            reloads,
            saves,
            verify: layout.verify,
        }
    }

    pub(super) fn checked_op(
        &mut self,
        flow: &Flow<'_>,
        i: usize,
        offset: usize,
        reuse: &mut Forward,
    ) -> Option<String> {
        let inst = &flow.body().insts[i];
        let op = inst.op;
        let promoted = reuse.small.at(i);
        let facts = promoted.unwrap_or_default();
        if let Some(layout) = self.layout.as_mut() {
            layout.facts = facts;
            layout.proven = None;
            layout.length_result = None;
            layout.available = reuse
                .headers
                .get(&i)
                .and_then(|src| reuse.proven.get(src))
                .copied();
        }
        let mut audit = if reuse.verify {
            facts.audit(op, flow.body().meta.num_regs)
        } else {
            String::new()
        };
        // @ref LLP 0037.000.000#3 — guard at the store. Only a
        // successful group check proves an ordinary own data slot.
        // An inherited read could depend on the other receiver.
        for r in reuse.reloads.iter().filter(|r| r.store == i) {
            if reuse.proven.contains_key(&r.from) && !reuse.reads.contains_key(&r.from) {
                write!(
                    audit,
                    "if (v{}==v{}) MISS; /* disjoint store */ ",
                    r.receiver, r.other
                )
                .unwrap();
                reuse.reads.insert(r.read, r.from);
            }
        }
        if let Some(source) = reuse.reads.get(&i) {
            if let Some(&group) = reuse.proven.get(source) {
                reuse.proven.insert(i, group);
            }
            let Op::GetById { obj, dst, atom, ic } = op else {
                return None;
            };
            let mut check = String::new();
            if reuse.verify {
                write!(check,"if(!ib4_read(vm,v{obj},{atom},ics+{ic},&tmp)) MISS; if(tmp!=field_{source}) __builtin_trap(); ").unwrap();
            }
            if facts.load && reuse.integers.contains(source) {
                write!(check, "n{dst}=narrow_{source}; ").unwrap();
                if reuse.verify {
                    write!(
                        check,
                        "if(ib4_box_i(n{dst})!=field_{source}) __builtin_trap(); "
                    )
                    .unwrap();
                }
            } else if facts.load {
                write!(check, "if(!ib4_narrow(field_{source},&n{dst})) MISS; ").unwrap();
            }
            return Some(format!("{audit}{check}v{dst}=field_{source};"));
        }
        let mut text = promoted
            .and_then(|f| f.lower(inst))
            .or_else(|| self.operation(flow, i, offset))?;
        if let Some(dst) = self.layout.as_ref().and_then(|l| l.length_result) {
            reuse.small.returned(flow, i, dst);
        }
        text.insert_str(0, &audit);
        if let Some(key) = self.layout.as_ref().and_then(|l| l.proven) {
            reuse.proven.insert(i, key);
        }
        if !reuse.saves.contains(&i) {
            return Some(text);
        }
        let (obj, value) = match op {
            Op::GetById { obj, dst, .. } => (obj, dst),
            Op::PutById { obj, val, .. } => (obj, val),
            _ => return None,
        };
        if self
            .layout
            .as_ref()
            .is_some_and(|l| l.level >= Level::Headers)
            && (facts.load || (matches!(op, Op::PutById { .. }) && facts.inputs.contains(value)))
        {
            reuse.integers.insert(i);
            write!(text, " narrow_{i}=n{value};").unwrap();
        }
        if reuse.proven.contains_key(&i) {
            return Some(format!("{text} field_{i}=v{value};"));
        }
        // An array length assignment, for example, can normalize -0.
        // Require an ordinary data-bearing object before executing the store.
        Some(format!(
            "if ((v{obj}&PTAG_MASK)!=PTAG_OBJECT || c[(uint32_t)v{obj}]!=CELL_OBJECT) MISS; {text} field_{i}=v{value};"
        ))
    }
}
