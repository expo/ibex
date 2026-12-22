//! Shape-check, receiver-narrowing, and slot-lookup helpers for `typed::Plan`.

use crate::analyze::FuncAnalysis;
use crate::typed::{Body, Plan};
use crate::typed_emit::{NULL_BIT, NULLISH, UNDEF_BIT, bits, global_def, single_fixed_or_null};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// C expression: slot of field `k` of family class `c` in the object in `reg` (255 absent, 254
/// unknown). `y<reg>` is the entry of its shape.
pub(super) fn field_slot(reg: u8, c: usize, k: usize) -> String {
    format!("ty_field(vm,r{reg},y{reg},{c},{k})")
}

/// C statements loading the header word of the family-class object in `reg` and the entry of its
/// shape, 0 when that is not known.
pub(super) fn load_shape(reg: u8) -> String {
    format!("q{reg}=ty_shape(cage,r{reg});y{reg}=ty_qe(q{reg});")
}

/// Whether a check in `code` already did that for `reg`.
pub(super) fn classifies(code: &str, reg: u8) -> bool {
    code.contains(&format!("q{reg}=ty_shape(cage,r{reg});y{reg}="))
}

impl<'a> Plan<'_, 'a> {
    /// Carry argument and return classes through the call graph, then give every body its final code.
    ///
    /// @ref LLP 0024#117-compile-time — a class can cross a long chain of wrappers
    /// without regenerating the entire graph at each hop. Keep the four-sweep
    /// instruction budget and bound the cheaper summary scans separately.
    pub(crate) fn settle_facts(
        &mut self,
        all: &[Option<FuncAnalysis>],
        bodies: &mut BTreeMap<u32, Body>,
        root_set: &BTreeSet<u32>,
        any_dyn: bool,
    ) {
        let analysis = |id: u32| all[id as usize].as_ref().unwrap();
        let mut remaining = 4 * bodies.keys().map(|&id| analysis(id).insts.len()).sum::<usize>();
        let mut converged = false;
        'propagate: for _ in 0..16 {
            let mut next_ret = BTreeMap::new();
            for (&id, b) in bodies.iter() {
                if let Some(rf) = b.ret_fact {
                    next_ret.insert(id, rf);
                }
            }
            let mut arg_acc: BTreeMap<u32, Vec<Option<u32>>> = BTreeMap::new();
            for b in bodies.values() {
                for (callee, a) in &b.call_args {
                    let fa_c = all[*callee as usize].as_ref().unwrap();
                    if (root_set.contains(callee) && (any_dyn || self.is_var_abi(*callee, fa_c)))
                        || (any_dyn && !self.owner.contains_key(callee))
                    {
                        continue;
                    }
                    let np = usize::from(all[*callee as usize].as_ref().unwrap().meta.num_params);
                    let slot = arg_acc.entry(*callee).or_insert_with(|| vec![Some(0); np]);
                    for (k, s) in slot.iter_mut().enumerate() {
                        let v = a.get(k).copied().flatten().or_else(|| (k >= a.len()).then_some(UNDEF_BIT));
                        *s = match (*s, v) {
                            (Some(cur), Some(x)) => {
                                let u = cur | x;
                                single_fixed_or_null(&self.classes, u).then_some(u)
                            }
                            _ => None,
                        };
                    }
                }
            }
            let mut next_param = BTreeMap::new();
            for (id, v) in arg_acc {
                let p: Vec<u32> = v.into_iter().map(|x| x.filter(|&m| (m & !NULLISH) != 0).unwrap_or(0)).collect();
                if p.iter().any(|&m| m != 0) {
                    next_param.insert(id, p);
                }
            }
            if next_ret == self.ret_facts && next_param == self.param_facts {
                converged = true;
                break;
            }
            let old_ret = std::mem::replace(&mut self.ret_facts, next_ret);
            let old_param = std::mem::replace(&mut self.param_facts, next_param);
            for (&id, body) in bodies.iter_mut() {
                if old_param.get(&id) == self.param_facts.get(&id)
                    && body.callees.iter().all(|f| old_ret.get(f) == self.ret_facts.get(f))
                {
                    continue;
                }
                let fa = analysis(id);
                if fa.insts.len() > remaining {
                    break 'propagate;
                }
                remaining -= fa.insts.len();
                let Some(next) = self.body(fa, None) else { break 'propagate };
                *body = next;
            }
        }
        // Regenerate every body with the final write sets and calling convention.
        // Only publish facts if these exact bodies give the same input to the solver.
        if converged {
            for (&id, body) in bodies.iter_mut() {
                let Some(next) = self.body(analysis(id), None)
                    .filter(|b| b.ret_fact == body.ret_fact && b.call_args == body.call_args)
                else {
                    converged = false;
                    break;
                };
                *body = next;
            }
        }
        if !converged {
            self.ret_facts.clear();
            self.param_facts.clear();
            for (&id, body) in bodies.iter_mut() {
                *body = self.body(analysis(id), None).expect("typed in the last pass");
            }
        }
    }

    pub(crate) fn is_var_abi(&self, id: u32, fa: &FuncAnalysis) -> bool {
        fa.meta.num_params > 3 || self.varargs.contains_key(&id)
    }

    pub(super) fn is_var_id(&self, id: u32) -> bool {
        self.num_params.get(&id).copied().unwrap_or(0) > 3 || self.varargs.contains_key(&id)
    }

    /// C condition: the object in `reg` (header word in `q<reg>`) is an instance of class `c`
    /// with every field inline. For fixed classes, `S<c>` caches `ty_s[c]`, the exact 64-bit
    /// header (minus `FLAG_REMEMBERED`) learned from the first instance, so one compare covers
    /// cell kind, flags, inline capacity and shape.
    pub(crate) fn is(&self, reg: u8, c: usize) -> String {
        if self.fixed(c) {
            if self.use_ctx { format!("q{reg}==ctx->s[{c}]") } else { format!("q{reg}==S{c}") }
        } else {
            format!("(rd_u32(cage+r{reg}+OFF_OBJ_PROTO)==ty_pv[{c}]&&ty_ec[ty_qe(q{reg})]=={}u)", c + 1)
        }
    }

    /// C condition: the object in `reg`, an instance of one of several known classes, is one of `c`.
    /// Its shape decides. A class caches one header, and instances can differ in inline capacity.
    pub(super) fn has_shape(&self, reg: u8, c: usize) -> String {
        if self.fixed(c) {
            let s = if self.use_ctx { format!("ctx->s[{c}]") } else { format!("S{c}") };
            format!("(uint32_t)(q{reg}>>32)==(uint32_t)({s}>>32)")
        } else {
            format!("ty_ec[ty_map[(uint32_t)(q{reg}>>32)]]=={}u", c + 1)
        }
    }

    /// Instances of class `c` all have one shape: no field is added after construction.
    pub(crate) fn fixed(&self, c: usize) -> bool {
        self.classes[c].fields.len() == self.classes[c].base && self.classes[c].defaults.is_empty()
    }

    /// C condition: the object in `reg` belongs to one of the classes in `mask`.
    pub(super) fn among(&self, reg: u8, mask: u32) -> String {
        bits(mask).map(|c| self.is(reg, c)).collect::<Vec<_>>().join("||")
    }

    /// C expression choosing `val(class)` by the class of the object in `reg`.
    pub(super) fn pick(&self, reg: u8, mask: u32, val: impl Fn(usize) -> String) -> String {
        let mut vals: Vec<(usize, String)> = bits(mask).map(|c| (c, val(c))).collect();
        let (_, mut e) = vals.pop().unwrap();
        for (c, v) in vals.into_iter().rev() {
            if v != e {
                e = format!("({}?{v}:{e})", self.has_shape(reg, c));
            }
        }
        e
    }

    /// Narrow `reg` to the classes in `cands`, emitting the check. `None` when no class can match.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn receiver(
        &self,
        code: &mut String,
        facts: &mut BTreeMap<u8, u32>,
        no_q: &mut BTreeSet<u8>,
        used: &mut u32,
        reg: u8,
        cands: u32,
        pc: usize,
    ) -> Option<u32> {
        // Every check and dispatch is a chain over the classes. Like an inline cache, stop at 4.
        if cands.count_ones() > 4 {
            return None;
        }
        *used |= cands;
        let full = |code: &mut String, no_q: &mut BTreeSet<u8>| {
            if self.use_ctx && cands.count_ones() == 1 {
                let c = cands.trailing_zeros() as usize;
                if self.root_cls == Some(c) && self.fixed(c) {
                    let _ = write!(
                        code,
                        "if(__builtin_expect(r{reg}!=ctx->root_tv,0)){{if(__builtin_expect((r{reg}&7u)||!r{reg},0))goto D{pc};q{reg}=ty_header(cage,r{reg});while(__builtin_expect(!(q{reg}==ctx->s[{c}]),0)){{if(!ty_learn(vm,r{reg},q{reg},{cands}u))goto D{pc};ctx->s[{c}]=ty_s[{c}];}}}}"
                    );
                    no_q.insert(reg);
                    return cands;
                }
            }
            let family = bits(cands).next().filter(|&c| cands.count_ones() == 1 && !self.fixed(c));
            let _ = write!(
                code,
                "if(__builtin_expect((r{reg}&7u)||!r{reg},0))goto D{pc};{}while(__builtin_expect(!({}),0)){{if(!ty_learn(vm,r{reg},q{reg},{cands}u))goto D{pc};{}}}",
                match family {
                    Some(_) => load_shape(reg),
                    None if bits(cands).all(|c| self.fixed(c)) => format!("q{reg}=ty_header(cage,r{reg});"),
                    None => format!("q{reg}=ty_shape(cage,r{reg});"),
                },
                match family {
                    Some(c) => format!("rd_u32(cage+r{reg}+OFF_OBJ_PROTO)==ty_pv[{c}]&&ty_ec[y{reg}]=={}u", c + 1),
                    None => self.among(reg, cands),
                },
                if family.is_some() {
                    format!("y{reg}=ty_qe(q{reg});")
                } else {
                    bits(cands)
                        .filter(|&c| self.fixed(c))
                        .map(|c| if self.use_ctx { format!("ctx->s[{c}]=ty_s[{c}];") } else { format!("S{c}=ty_s[{c}];") })
                        .collect::<String>()
                }
            );
            no_q.remove(&reg);
            cands
        };
        let m = match facts.get(&reg).copied() {
            // `pick` takes the last of several classes unchecked, and an allocation alone does not
            // make its class recognizable. Only a single class needs no check here.
            Some(m) if (m & NULLISH) == 0 && (m & cands) == m && m.count_ones() == 1 => return Some(m),
            Some(m) if (m & !NULLISH) & cands == 0 => return None,
            Some(m) if (m & NULLISH) != 0 && (m & !NULLISH).count_ones() == 1 && ((m & !NULLISH) & cands) == (m & !NULLISH) && self.fixed((m & !NULLISH).trailing_zeros() as usize) => {
                let nul = m & NULLISH;
                let cond = if nul == NULL_BIT {
                    format!("r{reg}==SV_NULL")
                } else if nul == UNDEF_BIT {
                    format!("r{reg}==SV_UNDEFINED")
                } else {
                    format!("r{reg}==SV_NULL||r{reg}==SV_UNDEFINED")
                };
                let _ = write!(code, "if(__builtin_expect({cond},0))goto D{pc};");
                m & !NULLISH
            }
            Some(m) if (m & NULLISH) == 0 && !no_q.contains(&reg) => {
                let _ = write!(code, "if(__builtin_expect(!({}),0))goto D{pc};", self.among(reg, m & cands));
                m & cands
            }
            _ if cands == 0 => return None,
            _ => full(code, no_q),
        };
        facts.insert(reg, m);
        Some(m)
    }

    pub(crate) fn mask(&self, has: impl Fn(usize) -> bool) -> u32 {
        (0..self.classes.len()).filter(|&c| has(c)).fold(0, |m, c| m | 1 << c)
    }

    /// The method `n` of class `c`, unless some instance has an own property of that name.
    pub(super) fn method(&self, c: usize, n: &[u8]) -> Option<u32> {
        self.slot(c, n).is_none().then_some(())?;
        self.classes[c].methods.get(n).map(|m| m.1).filter(|id| self.owner.get(id) == Some(&c))
    }

    /// Class whose constructor every definition of `reg` reaching `insts[at]` loads.
    pub(super) fn class_at(&self, fa: &FuncAnalysis, preds: &[Vec<usize>], at: usize, reg: u8) -> Option<usize> {
        let atom = global_def(fa, preds, at, reg)?;
        self.classes.iter().position(|c| c.path[..] == [atom])
    }

    /// `(class, field index)` when `n` is a field some instances of the single class in `m` add
    /// after construction.
    pub(crate) fn extra(&self, m: u32, n: &[u8]) -> Option<(usize, usize)> {
        let c = bits(m).next().filter(|_| m.count_ones() == 1)?;
        self.slot(c, n).filter(|&k| k >= self.classes[c].base).map(|k| (c, k))
    }

    /// Whether a property leads to a constructor. An object that holds one can be an instance
    /// itself, and `ty_enter` checks constructors only at entry, so ordinary code does the store.
    pub(crate) fn on_path(&self, atom: u16) -> bool {
        self.classes.iter().any(|c| c.path[1..].contains(&atom))
    }

    pub(crate) fn slot(&self, c: usize, n: &[u8]) -> Option<usize> {
        self.classes[c].fields.iter().position(|f| f.0 == n)
    }
}
