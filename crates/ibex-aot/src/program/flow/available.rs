//! @ref LLP 0037.000.000#3 — forward only on the checked path. Every
//! replacement names one dominating read or write of an ordinary object.
//! The consumer must guard the producer and may not transfer these facts
//! through a miss, reentry or a different loop entry.
use super::*;
use crate::program::Locations;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Available {
    receiver: Value,
    atom: u16,
    source: usize,
}

/// Use the SSA edge arguments, including move aliases. Backedges lose
/// all facts. No dependence on block visitation order survives a join.
fn transfer(edge: &Transfer, facts: &[Available]) -> BTreeMap<(u8, u16), usize> {
    let mut out = BTreeMap::new();
    for &(r, value) in &edge.arguments {
        for f in facts.iter().filter(|f| f.receiver == value) {
            out.insert((r, f.atom), f.source);
        }
    }
    out
}

impl Flow<'_> {
    /// Map an instruction index to the unique checked producer of that value.
    /// A consumer can further decline any source by passing a false guard.
    pub(crate) fn available_fields(
        &self,
        entry: usize,
        guard: impl Fn(usize) -> bool,
    ) -> BTreeMap<usize, usize> {
        self.available(entry, guard, false)
    }

    /// A successful group check covers all its fields. A consumer must
    /// additionally verify that the producer actually checked that group.
    pub(crate) fn available_headers(&self, entry: usize) -> BTreeMap<usize, usize> {
        self.available(entry, |_| true, true)
    }

    fn available(
        &self,
        entry: usize,
        guard: impl Fn(usize) -> bool,
        headers: bool,
    ) -> BTreeMap<usize, usize> {
        use DecodedOp::*;
        let mut result = BTreeMap::new();
        if !self.body.handlers.is_empty() {
            return result;
        }
        let mut incoming = BTreeMap::<usize, Vec<(usize, &Transfer)>>::new();
        for (n, b) in self.blocks.iter().enumerate() {
            for e in &b.successors {
                incoming.entry(e.target).or_default().push((n, e));
            }
        }
        let mut ends: Vec<Vec<Available>> = Vec::new();
        for (n, b) in self.blocks.iter().enumerate() {
            let pc = self.body.insts[b.range.start].pc;
            let mut facts = Vec::new();
            if b.range.start != entry
                && b.range.start != 0
                && let Some(pred) = incoming.get(&pc)
                && pred.iter().all(|&(p, e)| p < n && !e.charge)
            {
                let (p, e) = pred[0];
                let mut all = transfer(e, &ends[p]);
                for &(p, e) in &pred[1..] {
                    let next = transfer(e, &ends[p]);
                    all.retain(|k, v| next.get(k) == Some(v));
                }
                for ((register, atom), source) in all {
                    facts.push(Available {
                        receiver: Value {
                            origin: Origin::Parameter(pc),
                            register,
                        },
                        atom,
                        source,
                    });
                }
            }
            for i in b.range.clone() {
                let inst = &self.body.insts[i];
                let (_, checked) = Effects::of(inst);
                // Even different SSA inputs can hold aliases. A computed
                // key, a call or any field write kills all previous values.
                // An existing header may authorize this store. Discard
                // other receivers even if the stored atom differs.
                if headers
                    && let PutById { obj, .. } = inst.op
                    && let Some(receiver) = self.step(i).input(obj)
                    && let Some(prior) = facts.iter().find(|x| x.receiver == receiver)
                {
                    result.insert(i, prior.source);
                }
                if checked.calls
                    || checked.collects
                    || checked.writes
                        & (Locations::FIELDS | Locations::PROTOTYPES | Locations::INDEXED)
                        != 0
                {
                    facts.clear();
                }
                let (obj, atom, read) = match inst.op {
                    GetById { obj, atom, .. } => (obj, atom, true),
                    PutById { obj, atom, .. } => (obj, atom, false),
                    _ => continue,
                };
                let Some(receiver) = self.step(i).input(obj) else {
                    continue;
                };
                let atom = if headers { 0 } else { atom };
                if read
                    && let Some(prior) = facts
                        .iter()
                        .find(|x| x.receiver == receiver && x.atom == atom)
                {
                    result.insert(i, prior.source);
                } else if guard(i) {
                    facts.push(Available {
                        receiver,
                        atom,
                        source: i,
                    });
                }
            }
            ends.push(facts);
        }
        result
    }
}

/// A read spanning a single write to another receiver. The consumer
/// must prove a checked own field and emit the dynamic inequality at
/// the write, while both exact operands are still live.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reload {
    pub read: usize,
    pub store: usize,
    pub from: usize,
    pub receiver: u8,
    pub other: u8,
}

impl Flow<'_> {
    pub(crate) fn reloads(&self) -> Vec<Reload> {
        use DecodedOp::*;
        let mut out = Vec::new();
        if !self.body.handlers.is_empty() {
            return out;
        }
        for block in self.blocks() {
            for read in block.range.clone() {
                let GetById { obj, atom, .. } = self.body.insts[read].op else {
                    continue;
                };
                let Some(value) = self.step(read).input(obj) else {
                    continue;
                };
                let mut crossing = None;
                for from in (block.range.start..read).rev().take(32) {
                    let inst = &self.body.insts[from];
                    if let GetById {
                        obj: base,
                        atom: key,
                        ..
                    } = inst.op
                        && key == atom
                        && self.step(from).input(base) == Some(value)
                    {
                        if let Some((store, receiver, other)) = crossing {
                            out.push(Reload {
                                read,
                                store,
                                from,
                                receiver,
                                other,
                            });
                        }
                        break;
                    }
                    if let PutByVal { obj: other, .. } | PutByIdx { obj: other, .. } = inst.op {
                        let step = self.step(from);
                        let Some(&(receiver, _)) = step.live.iter().find(|(_, v)| *v == value)
                        else {
                            break;
                        };
                        if crossing.is_some() || step.input(other) == Some(value) {
                            break;
                        }
                        crossing = Some((from, receiver, other));
                        continue;
                    }
                    let (_, effects) = Effects::of(inst);
                    if effects.writes != 0 || effects.calls || effects.collects || effects.suspends
                    {
                        break;
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibex_compile::{CompileOptions, compile_source};

    fn count(body: &str) -> usize {
        counts(body).0
    }

    fn inspect<T>(body: &str, test: impl FnOnce(&Flow<'_>) -> T) -> T {
        let text = format!("function f(a,b,c) {{ {body} }} f({{x:0}},{{x:1}},0);");
        let bytes = compile_source(
            &text,
            &CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let graph =
            Program::analyze(&ibex_bc::verify_module_header(&bytes).unwrap(), None).unwrap();
        let f = graph
            .bodies
            .iter()
            .find(|f| f.meta.num_params == 3)
            .unwrap();
        let flow = Flow::new(&graph, f.fn_id).unwrap();
        assert!(flow.verify());
        assert!(flow.available_fields(0, |_| false).is_empty());
        test(&flow)
    }

    fn counts(body: &str) -> (usize, usize) {
        inspect(body, |flow| {
            (
                flow.available_fields(0, |_| true).len(),
                flow.available_headers(0).len(),
            )
        })
    }

    #[test]
    fn one_guard_for_one_still_live_receiver() {
        let candidates = |s| inspect(s, |flow| flow.reloads().len());
        assert_eq!(candidates("let n=a.x; b[c]=1; return n+a.x;"), 1);
        assert_eq!(candidates("let n=a.x; a[c]=1; return n+a.x;"), 0);
        assert_eq!(candidates("let n=a.x; b[c]=1; return n+a.y;"), 0);
        assert_eq!(candidates("let n=a.x; b[c]=1; b[c]=2; return n+a.x;"), 0);
        assert_eq!(candidates("let n=a.x; b[c]=1; b(); return n+a.x;"), 0);
        assert_eq!(candidates("let n=a.x; if(c)b[c]=1; return n+a.x;"), 0);
    }

    #[test]
    fn forward_at_a_join_only_with_a_common_guarded_source() {
        assert_eq!(count("a.x=1; if(c) c++; return a.x+c;"), 1);
        assert_eq!(count("let x=a.x; if(c) b.x=2; return x+a.x;"), 0);
        assert_eq!(count("a.x=1; b[c]=2; return a.x;"), 0);
        assert_eq!(count("let x=a.x; b(); return x+a.x;"), 0);
        assert_eq!(count("let x=a.x; if(c) a=b; return x+a.x;"), 0);
    }

    #[test]
    fn separate_header_and_value_dependencies() {
        assert_eq!(counts("let x=a.x; return x+a.y;"), (0, 1));
        assert_eq!(counts("let x=a.x; a.y=x; return a.z;"), (0, 2));
        assert_eq!(counts("let x=a.x; b[c]=x; return a.y;"), (0, 0));
        assert_eq!(counts("let x=a.x; if(c) a=b; return x+a.y;"), (0, 0));
        assert_eq!(counts("let x=a.x; b(); return x+a.y;"), (0, 0));
    }
}
