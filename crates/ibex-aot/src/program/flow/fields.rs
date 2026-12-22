//! @ref LLP 0037.000.000#3 — an unpublished object's own field survives
//! effects on reachable locations. Lose the proof on the first possible
//! alias, including a copy, a capture or an argument to any call.
use super::*;
use ibex_bc::ModuleView;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq)]
struct Local {
    allocation: usize,
    atoms: Vec<u32>,
    stores: BTreeMap<u8, usize>,
}

type Facts = BTreeMap<u8, Local>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Field {
    pub allocation: usize,
    pub store: usize,
    pub read: usize,
    pub slot: u8,
}

fn keys(view: &ModuleView<'_>, tid: u16) -> Option<Vec<u32>> {
    let entries = view.obj_template(tid)?;
    if entries.len() > 64 {
        return None;
    }
    let mut seen = BTreeSet::new();
    entries
        .into_iter()
        .map(|(id, _)| {
            let key = view.string_to_rust(id)?;
            if key.is_empty()
                || key == "__proto__"
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_alphabetic() || matches!(b, b'$' | b'_'))
                || !seen.insert(key)
            {
                return None;
            }
            Some(id)
        })
        .collect()
}

impl Flow<'_> {
    /// The incoming object, slot and value must be the same on every edge.
    /// A backedge clears the facts at that header. A fresh allocation inside
    /// the loop can establish new facts within an iteration.
    pub fn private_fields(&self, view: &ModuleView<'_>) -> Vec<Field> {
        use DecodedOp::*;
        let f = self.body;
        if !f.handlers.is_empty() || !f.insts.iter().any(|i| matches!(i.op, PutOwnBySlot { .. })) {
            return vec![];
        }
        let mut incoming = BTreeMap::<usize, Vec<usize>>::new();
        for (n, block) in self.blocks.iter().enumerate() {
            for edge in &block.successors {
                incoming.entry(edge.target).or_default().push(n);
            }
        }
        let mut output = Vec::<Facts>::new();
        let mut fields = vec![];
        for block in &self.blocks {
            let pc = f.insts[block.range.start].pc;
            let mut facts = Facts::new();
            if let Some(pred) = incoming.get(&pc)
                && let Some(first) = output.get(pred[0])
            {
                for (&reg, local) in first {
                    if pred
                        .iter()
                        .all(|&p| output.get(p).and_then(|m| m.get(&reg)) == Some(local))
                    {
                        facts.insert(reg, local.clone());
                    }
                }
            }
            for i in block.range.clone() {
                let op = f.insts[i].op;
                let (uses, defs) = op_use_def(op, f.meta.num_regs);
                for r in uses.iter() {
                    let Some(local) = facts.get_mut(&r) else {
                        continue;
                    };
                    match op {
                        PutOwnBySlot { obj, slot, val } if obj == r && val != r => {
                            local.stores.insert(slot, i);
                        }
                        GetById { obj, atom, .. }
                            if obj == r && local.atoms.contains(&u32::from(atom)) =>
                        {
                            let slot = local
                                .atoms
                                .iter()
                                .position(|&k| k == u32::from(atom))
                                .unwrap() as u8;
                            if let Some(&store) = local.stores.get(&slot) {
                                fields.push(Field {
                                    allocation: local.allocation,
                                    store,
                                    read: i,
                                    slot,
                                });
                            }
                        }
                        _ => {
                            facts.remove(&r);
                        }
                    }
                }
                for dst in defs.iter() {
                    facts.remove(&dst);
                }
                if let NewObjectWithBuffer { dst, tid } = op
                    && let Some(atoms) = keys(view, tid)
                {
                    facts.insert(
                        dst,
                        Local {
                            allocation: i,
                            atoms,
                            stores: BTreeMap::new(),
                        },
                    );
                }
            }
            output.push(facts);
        }
        fields
    }
}
