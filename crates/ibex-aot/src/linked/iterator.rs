//! @ref LLP 0037.000#113 — compile a forward prefix after an observable iterator
//! step. All speculative registers, including the inlined activation, are local.
//! No operation before publication may allocate, observe the frame or call JS.
use super::analyze;
use crate::{
    PgoFeedback,
    analyze::{DecodedOp as Op, FuncAnalysis, analyze_function},
    program::Predictions,
};
use ibex_bc::ModuleView;
use std::{collections::BTreeMap, fmt::Write};

pub struct Step {
    pub owner: u32,
    pub pc: usize,
    pub delta: usize,
    pub id: u32,
    pub hits: u64,
    ops: String,
    stores: String,
}

pub fn candidates(
    view: &ModuleView<'_>,
    id: u32,
    selected: impl Fn(u32) -> bool,
    fb: &PgoFeedback,
) -> Result<Vec<Step>, String> {
    plan(view, id, selected, Predictions::Observed(fb), Reuse::None)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reuse {
    None,
    Methods,
    Keys,
}

// @ref LLP 0037.000#185 — share a prototype check over the pure
// prefix only. The standalone SSA entry still publishes every slot.
pub(super) fn plan(
    view: &ModuleView<'_>,
    id: u32,
    selected: impl Fn(u32) -> bool,
    fb: Predictions<'_>,
    reuse: Reuse,
) -> Result<Vec<Step>, String> {
    let Some(m) = view.function_meta(id) else {
        return Ok(vec![]);
    };
    if m.flags & (ibex_bc::FUNC_FLAG_GENERATOR | ibex_bc::FUNC_FLAG_ASYNC) != 0
        || m.num_regs > 128
        || m.code_len > 8192
        || match fb {
            Predictions::Observed(p) => p
                .mono_calls
                .range((id, 0)..=(id, u32::MAX))
                .next()
                .is_none(),
            Predictions::Static(g) => g.functions[id as usize].calls.is_empty(),
        }
    {
        return Ok(vec![]);
    }
    let code = view.function_code(&m).ok_or("missing function code")?;
    let ops = ibex_bc::decode::decode_all(code).map_err(|e| e.to_string())?;
    if !ibex_bc::decode::distinct_inline_caches(code, &ops) {
        return Ok(vec![]);
    }
    let Ok(fa) = analyze_function(view, id) else {
        return Ok(vec![]);
    };
    // The enclosing loop may have an iterator-close handler. Every failure
    // resumes at the first instruction inside the original protected range.
    Ok(fa
        .insts
        .iter()
        .enumerate()
        .filter_map(|(i, inst)| {
            matches!(inst.op, Op::IterNext { .. })
                .then(|| prefix(view, &selected, fb, &fa, i, reuse))?
        })
        .collect())
}

type Frame = BTreeMap<u8, String>;
#[derive(Default)]
struct Trace {
    text: String,
    serial: usize,
    doubles: BTreeMap<String, String>,
    maps: usize,
    reuse: bool,
    cursor: Option<String>,
    keys: BTreeMap<String, usize>,
    methods: BTreeMap<(&'static str, u16), usize>,
}

impl Trace {
    fn define(&mut self, frame: &mut Frame, dst: u8, expression: String) {
        let n = self.serial;
        self.serial += 1;
        writeln!(
            self.text,
            "uint64_t v{n}; {}",
            expression.replace('$', &format!("v{n}"))
        )
        .unwrap();
        frame.insert(dst, format!("v{n}"));
    }
    // Arithmetic and Math.log observe numbers, never a NaN payload. Keep the
    // unboxed chain and canonicalize only for a boxed consumer or recovery.
    fn number(&mut self, v: &str) -> String {
        if let Some(n) = self.doubles.get(v) {
            return n.clone();
        }
        writeln!(self.text, "TRY({v}<FIRST_TAG_BITS);").unwrap();
        let d = format!("u64_to_f64({v})");
        self.doubles.insert(v.into(), d.clone());
        d
    }
    fn arithmetic(&mut self, f: &mut Frame, dst: u8, exp: String) {
        let n = self.serial;
        self.serial += 1;
        writeln!(self.text, "double d{n}={exp};").unwrap();
        let v = format!("f64_to_u64(d{n})");
        self.doubles.insert(v.clone(), format!("d{n}"));
        f.insert(dst, v);
    }
    fn emit(
        &mut self,
        view: &ModuleView<'_>,
        f: &mut Frame,
        op: &Op,
        pics: &'static str,
    ) -> Option<()> {
        use Op::*;
        let reg = |i| f.get(&i).cloned();
        let (dst, expr) = match *op {
            Mov { dst, src } => {
                f.insert(dst, reg(src)?);
                return Some(());
            }
            LoadFalse(dst) => (dst, "$=ETAG_FALSE;".into()),
            LoadTrue(dst) => (dst, "$=ETAG_TRUE;".into()),
            LoadUndef(dst) => (dst, "$=ETAG_UNDEFINED;".into()),
            LoadI8 { dst, imm } => (dst, format!("$=f64_to_u64({imm}.0);")),
            LoadConstF64 { dst, idx } => {
                let d = view.const_f64(idx)?;
                if !d.is_finite() {
                    return None;
                }
                (dst, format!("$=UINT64_C({});", d.to_bits()))
            }
            RequireObject { src } => {
                writeln!(self.text, "TRY(obj({}));", reg(src)?).unwrap();
                return Some(());
            }
            GetGlobalById { dst, ic, .. } => (
                dst,
                format!(
                    "TRY(vm->global_obj && c[vm->global_obj]==CELL_OBJECT && inline_pic_get_own_props(c,vm->global_obj,{pics}+{ic},&$));"
                ),
            ),
            GetById { dst, obj, ic, .. } => {
                let x = reg(obj)?;
                (
                    dst,
                    format!(
                        "TRY(obj({x}) && c[(uint32_t){x}]==CELL_OBJECT && inline_pic_get_own_props(c,(uint32_t){x},{pics}+{ic},&$));"
                    ),
                )
            }
            GetByVal { dst, obj, key } => {
                let (x, k) = (reg(obj)?, reg(key)?);
                (
                    dst,
                    format!(
                        "TRY(obj({x}) && (word(c+(uint32_t){x}) & (255u|FLAG_ARRAY_HAS_INDEX_PROPS))==CELL_ARRAY && {k}<FIRST_TAG_BITS && ibex_aot_compact_get_by_val(vm,c,{x},{k},&$)==1);"
                    ),
                )
            }
            CallProp1 {
                dst,
                obj,
                a0,
                ic,
                atom,
            } => {
                self.maps += 1;
                if self.reuse {
                    let (map, key) = (reg(obj)?, reg(a0)?);
                    let method = (pics, atom);
                    let n = self.maps;
                    // No publication, call to guest code or mutation of the
                    // method slot can occur anywhere in this prefix. Keep the
                    // receiver and lookup checks local to each access.
                    let bid = if let Some(&prior) = self.methods.get(&method) {
                        writeln!(
                            self.text,
                            "TRY(obj({map}) && c[(uint32_t){map}]==CELL_MAP &&
    !word(c+(uint32_t){map}+OFF_COLL_PROPS) &&
    word(c+(uint32_t){map}+OFF_COLL_PROTO)==vm->map_proto);"
                        )
                        .ok()?;
                        prior
                    } else {
                        writeln!(
                            self.text,
                            "uint32_t bid{n}=cached_map_method(vm,c,{pics}[{ic}].entries,{map});
TRY(bid{n}==BID_MAP_GET || bid{n}==BID_MAP_HAS);"
                        )
                        .ok()?;
                        self.methods.insert(method, n);
                        n
                    };
                    let lookup = if let Some(it) = self.cursor.as_ref() {
                        // The frame maps a register to its current SSA value. Reassignment
                        // therefore starts a different lookup even at the same key register.
                        let id = *self.keys.entry(key.clone()).or_insert_with(|| {
                            writeln!(self.text, "Ib4MapKey key{n}=ib4_map_key(vm,c,{key},{it});")
                                .unwrap();
                            n
                        });
                        format!("TRY(ib4_map_read(vm,c,{map},{key},bid{bid},key{id},&$));")
                    } else {
                        format!("TRY(try_resolved_map_lookup(vm,c,{map},{key},bid{bid},&$));")
                    };
                    self.define(f, dst, lookup);
                    return Some(());
                }
                (
                    dst,
                    format!(
                        "TRY(try_cached_map_lookup(vm,c,{pics}[{ic}].entries,{},{},&$));",
                        reg(obj)?,
                        reg(a0)?
                    ),
                )
            }
            CallThis1 {
                dst, callee, a0, ..
            } => {
                writeln!(self.text, "TRY(native(vm,{},BID_MATH_LOG));", reg(callee)?).ok()?;
                let x = self.number(&reg(a0)?);
                self.arithmetic(f, dst, format!("log({x})"));
                return Some(());
            }
            Add { dst, a, b } | Sub { dst, a, b } | Mul { dst, a, b } | Div { dst, a, b } => {
                let sign = match *op {
                    Add { .. } => '+',
                    Sub { .. } => '-',
                    Mul { .. } => '*',
                    _ => '/',
                };
                let (x, y) = (self.number(&reg(a)?), self.number(&reg(b)?));
                self.arithmetic(f, dst, format!("{x}{sign}{y}"));
                return Some(());
            }
            _ => return None,
        };
        self.define(f, dst, expr);
        Some(())
    }
}

fn prefix(
    view: &ModuleView<'_>,
    selected: impl Fn(u32) -> bool,
    fb: Predictions<'_>,
    fa: &FuncAnalysis,
    start: usize,
    reuse: Reuse,
) -> Option<Step> {
    let owner = fa.fn_id;
    let pc = fa.insts[start].pc;
    // @ref LLP 0037.000#239 — reading an iterator slot requires a live
    // register. The value at entry, before any speculative reassignments,
    // only supplies a possible position to probe.
    let cursor = if reuse == Reuse::Keys {
        let Op::IterNext { iter, dst, .. } = fa.insts[start].op else {
            return None;
        };
        Some(if iter != dst && fa.live_in[start + 1].contains(iter) {
            format!("r[{iter}]")
        } else {
            "ETAG_UNDEFINED".into()
        })
    } else {
        None
    };
    let mut trace = Trace {
        reuse: reuse != Reuse::None,
        cursor,
        ..Trace::default()
    };
    let mut f: Frame = (0..u8::try_from(fa.meta.num_regs).ok()?)
        .map(|i| (i, format!("r[{i}]")))
        .collect();
    let mut call = None;
    let mut pos = start + 1;
    for _ in 0..64 {
        let inst = fa.insts.get(pos)?;
        match inst.op {
            Op::Jmp { target } | Op::Jmp32 { target } if target > inst.pc => {
                pos = *fa.pc_to_idx.get(&target)?;
                continue;
            }
            Op::JTrue { cond, target } | Op::JFalse { cond, target }
                if call.is_none() && target > inst.pc =>
            {
                let x = f.get(&cond)?;
                if matches!(inst.op, Op::JTrue { .. }) {
                    writeln!(trace.text, "TRY({x}==ETAG_TRUE || {x}==f64_to_u64(1.0));").ok()?;
                } else {
                    writeln!(
                        trace.text,
                        "TRY({x}==ETAG_FALSE || {x}==ETAG_UNDEFINED || {x}==ETAG_NULL || !{x});"
                    )
                    .ok()?;
                }
                pos = *fa.pc_to_idx.get(&target)?;
                continue;
            }
            Op::Call { dst, base, argc } if call.is_none() => {
                // @ref LLP 0037.000#113 — one guarded child. The live
                // target test below runs even for a unique static origin.
                let (id, hits) = match fb {
                    Predictions::Observed(p) => {
                        let last = (inst.pc + inst.len - 1) as u32;
                        let &(id, hits) = p.mono_calls.get(&(owner, last))?;
                        if hits == 0 {
                            return None;
                        }
                        (id, hits)
                    }
                    Predictions::Static(_) => {
                        let target = fb.targets(fa, inst).into_iter().find(|&id| {
                            selected(id)
                                && view
                                    .function_meta(id)
                                    .is_some_and(|m| m.num_params == u16::from(argc))
                        })?;
                        (target, 0)
                    }
                };
                if !selected(id) {
                    return None;
                }
                let leaf = analyze(view, id).ok()?;
                if leaf.meta.num_params != u16::from(argc) || leaf.insts.len() > 64 {
                    return None;
                }
                let mut virtual_frame = Frame::new();
                for arg in 0..argc {
                    virtual_frame
                        .insert(arg, f.get(&base.checked_add(2)?.checked_add(arg)?)?.clone());
                }
                writeln!(trace.text, "TRY(clo(vm,{},{}u));", f.get(&base)?, id).ok()?;
                let (ret, ops) = leaf.insts.split_last()?;
                for child in ops {
                    trace.emit(view, &mut virtual_frame, &child.op, "child")?;
                }
                let Op::Ret(src) = ret.op else { return None };
                f.insert(dst, virtual_frame.get(&src)?.clone());
                call = Some((id, hits));
            }
            _ => {
                if trace.emit(view, &mut f, &inst.op, "ics").is_none() {
                    break;
                }
            }
        }
        pos += 1;
    }
    let (id, hits) = call?;
    if trace.maps < 2 {
        return None;
    }
    let delta = fa.insts.get(pos)?.pc.checked_sub(pc)?;
    // Parallel copy, including scratch registers observable by a handler.
    let mut stores = String::new();
    for (reg, value) in f {
        if reuse != Reuse::None && !fa.live_in[pos].contains(reg) {
            continue;
        }
        if value != format!("r[{reg}]") {
            writeln!(trace.text, "uint64_t s{reg}={value};").ok()?;
            writeln!(stores, "r[{reg}]=s{reg};").ok()?;
        }
    }
    Some(Step {
        owner,
        pc,
        id,
        hits,
        delta,
        ops: trace.text,
        stores,
    })
}

impl Step {
    /// The caller must first bind the enclosing activation to the verified image.
    pub fn body(&self, entry: &str) -> String {
        let Self {
            owner,
            id,
            delta,
            ops,
            stores,
            ..
        } = self;
        format!(
            r#"
    TRY(!vm->gc_stress && {id}u<vm->num_funcs);
    const FuncExecMeta *fn=vm->funcs+{id};
    TRY(fn->code && fn->aot_fn=={entry} && vm->frames_end-fp>1 &&
        vm->reg_stack_end-(fp->regs+fp->num_regs)>=fn->num_regs && vm->aot_depth<IBEX_AOT_MAX_DEPTH);
    uint8_t *c=vm->cage_base;
    const Pic4 *ics=vm->funcs[{owner}].ics, *child=fn->ics;
    TRY(ics && child);
    {ops}
    {stores}
    COUNT(turns);
    return {delta}u;
"#
        )
    }
}
