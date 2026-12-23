//! @ref LLP 0037.000.000#3 — link verified bodies before native selection.
//!
//! Every function is a potential entry through an escaped closure. Keep even
//! uncompiled bodies in the graph. A missing edge is an unknown call, never
//! permission to infer purity. Predictions are useful only behind a live guard.

use crate::analyze::{DecodedOp::*, FuncAnalysis, Inst, analyze_function, op_use_def};
use crate::{PgoFeedback, fnv1a64, predicted_captures};
use ibex_bc::{ModuleView, VerifyCache, verify_function_demands_cached};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

mod effects;
mod reach;
#[cfg(feature = "linked-regions")]
pub(crate) use reach::kinds;
pub(crate) use reach::{Predictions, Reach, Targets};
pub mod flow;
pub use effects::{Effects, Locations};

/// The target and receiver are distinct, including on a method lookup.
/// Preserve argument order and repeated arguments for identity on a miss.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallSite {
    pub dst: u8,
    pub target: Option<u8>,
    pub receiver: Option<u8>,
    pub args: Vec<u8>,
    pub lookup: Option<(u16, u8)>,
}

pub(crate) fn short_call(inst: &Inst) -> Option<CallSite> {
    let (dst, target, receiver, args, lookup) = match inst.op {
        Call0 { dst, callee } => (dst, Some(callee), None, vec![], None),
        Call1 { dst, callee, a0 } => (dst, Some(callee), None, vec![a0], None),
        Call2 {
            dst,
            callee,
            a0,
            a1,
        } => (dst, Some(callee), None, vec![a0, a1], None),
        Call3 {
            dst,
            callee,
            a0,
            a1,
            a2,
        } => (dst, Some(callee), None, vec![a0, a1, a2], None),
        CallThis0 {
            dst,
            callee,
            this_r,
        } => (dst, Some(callee), Some(this_r), vec![], None),
        CallThis1 {
            dst,
            callee,
            this_r,
            a0,
        } => (dst, Some(callee), Some(this_r), vec![a0], None),
        CallThis2 {
            dst,
            callee,
            this_r,
            a0,
            a1,
        } => (dst, Some(callee), Some(this_r), vec![a0, a1], None),
        CallProp0 { dst, obj, atom, ic } => (dst, None, Some(obj), vec![], Some((atom, ic))),
        CallProp1 {
            dst,
            obj,
            atom,
            ic,
            a0,
        } => (dst, None, Some(obj), vec![a0], Some((atom, ic))),
        CallProp2 {
            dst,
            obj,
            atom,
            ic,
            a0,
            a1,
        } => (dst, None, Some(obj), vec![a0, a1], Some((atom, ic))),
        _ => return None,
    };
    Some(CallSite {
        dst,
        target,
        receiver,
        args,
        lookup,
    })
}

impl CallSite {
    pub fn at(inst: &Inst) -> Option<Self> {
        if let Call { dst, base, argc } = inst.op {
            let args = (0..argc)
                .map(|i| base.checked_add(2)?.checked_add(i))
                .collect::<Option<Vec<_>>>()?;
            return Some(Self {
                dst,
                target: Some(base),
                receiver: Some(base.checked_add(1)?),
                args,
                lookup: None,
            });
        }
        short_call(inst)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prediction {
    Closure(u32),
    Capture(u32),
    Profile(u32),
    /// A speculative target reached via the whole-program value graph.
    Origin(u32),
}

impl Prediction {
    pub fn id(self) -> u32 {
        match self {
            Self::Closure(id) | Self::Capture(id) | Self::Profile(id) | Self::Origin(id) => id,
        }
    }
}

#[derive(Debug)]
pub struct Edge {
    pub index: usize,
    pub site: CallSite,
    pub prediction: Option<Prediction>,
    /// Lower bound from monomorphic feedback. Zero also means "unknown".
    pub hits: u64,
}

#[derive(Debug, Default)]
pub struct Summary {
    pub calls: Vec<Edge>,
    /// Guarded alternatives by bytecode PC when there is no single prediction.
    pub alternatives: BTreeMap<usize, Box<[u32]>>,
    /// Effects of normal execution, including misses.
    pub effects: Effects,
    /// Hypothetical effects if *all* calls and operations take the predicted
    /// path. Only a cost estimate. Never use this to invalidate fewer facts.
    pub guarded: Effects,
}

pub struct Program {
    pub digest: u64,
    pub bodies: Vec<FuncAnalysis>,
    pub functions: Vec<Summary>,
}

impl Program {
    /// The caller has verified the module header. Check each body before
    /// interpreting any register or trusting its closure operand demands.
    pub fn analyze(view: &ModuleView<'_>, feedback: Option<&PgoFeedback>) -> Result<Self, String> {
        let n = view.header.num_functions;
        let mut cache = VerifyCache::new(n as usize);
        let mut bodies = Vec::with_capacity(n as usize);
        for id in 0..n {
            let demands = verify_function_demands_cached(view, id, &mut cache)
                .map_err(|e| format!("cannot link fn#{id}: {e}"))?;
            let mut body = analyze_function(view, id)?;
            body.upval_demands = demands;
            bodies.push(body);
        }
        let digest = fnv1a64(view.bytes);
        let feedback = feedback.filter(|p| p.module_hash != 0 && p.module_hash == digest);
        let all: BTreeSet<_> = (0..n).collect();
        let captures = predicted_captures(view, &all);
        let mut functions: Vec<_> = bodies
            .iter()
            .map(|body| summarize(body, n, &captures, feedback))
            .collect();
        propagate(&mut functions);
        Ok(Self {
            digest,
            bodies,
            functions,
        })
    }
}

fn summarize(
    body: &FuncAnalysis,
    count: u32,
    captures: &BTreeMap<(u32, u8), u32>,
    feedback: Option<&PgoFeedback>,
) -> Summary {
    let mut summary = Summary::default();
    let mut local = [None; 256];
    // A captured closure loaded in the straight-line prologue often feeds
    // every trip through a loop. Preserve its prediction across joins only
    // when there is no other definition. It remains a hint on every use.
    let mut written = [0u8; 256];
    for inst in &body.insts {
        for dst in op_use_def(inst.op, body.meta.num_regs).1.iter() {
            written[dst as usize] = written[dst as usize].saturating_add(1);
        }
        if let IterNext { dst, .. } = inst.op {
            written[dst as usize] = 2;
        }
    }
    let mut invariant = [None; 256];
    let mut prologue = true;
    let id = body.fn_id;
    let capture = |uv| captures.get(&(id, uv)).copied().map(Prediction::Capture);
    for (index, inst) in body.insts.iter().enumerate() {
        if body.cfg_label_pcs.contains(&inst.pc) {
            prologue = false;
            local = invariant;
        }
        let op = inst.op;
        let (all, mut guarded) = Effects::of(inst);
        summary.effects.include(all);
        if let Some(site) = CallSite::at(inst) {
            let end = (inst.pc + inst.len - 1) as u32;
            let profile = feedback
                .and_then(|p| p.mono_calls.get(&(id, end)))
                .copied()
                .filter(|&(target, hits)| target < count && hits != 0);
            let prediction = profile
                .map(|(target, _)| Prediction::Profile(target))
                .or_else(|| local[site.target? as usize])
                .filter(|p| p.id() < count);
            if prediction.is_none() {
                guarded = Effects::UNKNOWN;
            }
            summary.calls.push(Edge {
                index,
                site,
                prediction,
                hits: profile.map_or(0, |(_, hits)| hits),
            });
        }
        summary.guarded.include(guarded);
        // Keep only hints. A conditional definition or a join can always
        // discard one. The actual closure and module must still match.
        let value = match op {
            NewClosure { fn_id, .. } | NewClosure1 { fn_id, .. } => {
                Some(Prediction::Closure(u32::from(fn_id)))
            }
            GetUpval { idx, .. } => capture(idx),
            Mov { src, .. } | LoadCell { cell: src, .. } => local[src as usize],
            _ => None,
        };
        let (_, defs) = op_use_def(op, body.meta.num_regs);
        for dst in defs.iter() {
            local[dst as usize] = match op {
                GetUpvals {
                    start, dst: first, ..
                } => capture(start + (dst - first)),
                _ => value,
            };
            if prologue && written[dst as usize] == 1 {
                invariant[dst as usize] = local[dst as usize];
            }
        }
        prologue &= op.jump_target().is_none()
            && !matches!(op, Ret(_) | RetUndef | Throw(_) | ThrowError { .. });
        if let IterNext { dst, .. } = op {
            local[dst as usize] = None;
        }
    }
    summary
}

// A monotone worklist handles mutual recursion without a host recursion limit.
// Dynamic calls already widen their caller to UNKNOWN. A resolved call still
// includes a possible miss in the ordinary summary.
fn propagate(functions: &mut [Summary]) {
    let mut parents = vec![Vec::new(); functions.len()];
    for (caller, summary) in functions.iter().enumerate() {
        for edge in &summary.calls {
            if let Some(target) = edge.prediction {
                parents[target.id() as usize].push(caller);
            }
        }
    }
    let mut ready: VecDeque<_> = (0..functions.len()).collect();
    let mut queued = vec![true; functions.len()];
    while let Some(i) = ready.pop_front() {
        queued[i] = false;
        let effects = functions[i].guarded;
        for &caller in &parents[i] {
            if functions[caller].guarded.include(effects) && !queued[caller] {
                ready.push_back(caller);
                queued[caller] = true;
            }
        }
    }
}

#[cfg(test)]
mod tests;
