//! Native links in a bounded, certified object graph.
//! @ref LLP 0024#33-static-whole-program-aot — commit only a completed call tree.
use super::{Body, Plan};
use crate::analyze::{DecodedOp::*, FuncAnalysis};
use crate::closed_world::name;
use crate::typed_cert::{CertPlan, FieldSpec};
use crate::typed_emit::{FlowState, NULL_BIT, NULLISH, UNDEF_BIT, bits, callee_site, smi};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

pub(crate) struct Facts {
    valid: bool,
    objects: BTreeMap<u8, u32>,
    arrays: BTreeMap<u8, Option<usize>>,
    ints: BTreeSet<u8>,
    bools: BTreeSet<u8>,
}
impl Facts {
    pub(super) fn new(s: &FlowState<'_>) -> Self {
        Self {
            valid: false,
            objects: s.facts.clone(),
            arrays: s.arrs.clone(),
            ints: s.smis.clone(),
            bools: s.bools.clone(),
        }
    }
    pub(super) fn check_receiver(
        &mut self,
        op: crate::analyze::DecodedOp,
        after: &FlowState<'_>,
        typed: bool,
    ) {
        self.valid = typed
            && match op {
                GetById { obj, .. }
                | PutById { obj, .. }
                | CallProp0 { obj, .. }
                | CallProp1 { obj, .. }
                | CallProp2 { obj, .. }
                | CallThis1 { this_r: obj, .. }
                | CallThis2 { this_r: obj, .. } => {
                    let classes = |m: &u32| m & !NULLISH;
                    self.objects.get(&obj).map(classes) == after.facts.get(&obj).map(classes)
                }
                _ => true,
            };
    }
    fn receiver(&self, r: u8, out: &mut String) -> Option<u32> {
        let m = *self.objects.get(&r)?;
        if m & UNDEF_BIT != 0 || m & !NULLISH == 0 {
            return None;
        }
        if m & NULL_BIT != 0 {
            write!(out, "NG_CHECK(r{r});").ok()?;
        }
        Some(m & !NULLISH)
    }
}

/// No exits, allocations or GC during the private execution. A failed
/// check discards all writes, including writes to indexed storage.
/// @ref LLP 0004#budget-refill-and-backing-storage — renew only ordinary unlimited grants.
pub(crate) fn entry(out: &mut String, id: u32, need: u32, stat: usize, dynamic: u8) {
    let _ = writeln!(
        out,
        r#"
static __attribute__((noinline)) TyRet ng_try(VmState *vm, const NgRefs *refs, uint32_t fuel) {{
    NgGraph graph;
    if (vm->fuel_remaining_u64 == UINT64_MAX && ng_import(&graph,vm->cage_base,refs)) {{
        uint64_t spent = vm->fuel_spent;
        uint32_t granted = vm->fuel_slice_granted;
        NgResult ret = ng_run(vm,graph.nodes,fuel);
        if (ret.left) {{
            ng_commit(vm->cage_base,&graph);
            return (TyRet){{ng_slot(ret.v),0u,ret.left,0u}};
        }}
        vm->fuel_spent = spent;
        vm->fuel_slice_granted = granted;
    }}
    return (TyRet){{0u,1u,0u,0u}};
}}
/* Interning at the first entry can allocate, so that entry must come from ordinary code. */
static TyRet ng_call(VmState *vm, CallFrame *fp, uint32_t tv, uint32_t fuel) {{
    NgRefs refs;
    TyRet ret = {{0u,1u,0u,0u}};
    if (fuel <= 1u+{need}u || (tv & 7u) || !tv || !TY_LOCK()) return ret;
    if (ty_interned && ibex_aot_ty_allowed(vm,TY_ARGS) == ty_serial && vm->cur_module_id == ty_module &&
        !ty_stat[{stat}].general && ty_fast(vm,fp,ty_dep_{id},TY_DEPS_{id},{dynamic}) &&
        ty_certify_{id}(vm,tv,&refs)) ret = ng_try(vm,&refs,fuel-1u);
    ty_owed = 0u; /* the next ordinary entry must not pay for these checks */
    TY_UNLOCK();
    return ret;
}}
static __attribute__((noinline)) TyRet ng_entry(VmState *vm, CallFrame *fp, uint32_t tv, const uint32_t *a) {{
    NgRefs refs;
    if (!ty_certify_{id}(vm,tv,&refs)) return tyr_{id}(vm,fp,tv,a);
    TyRet ret=ng_try(vm,&refs,vm->fuel_budget_left);
    if (!ret.st) return ret;
    return tycr_{id}(vm,fp,tv,a);
}}
#undef NG_FAIL
#undef NG_CHECK
"#
    );
}

pub(crate) fn emit(
    p: &Plan,
    cp: &CertPlan,
    all: &[Option<FuncAnalysis>],
    bodies: &BTreeMap<u32, Body>,
) -> Option<String> {
    if cp.root_nf == 0 || cp.tree.len() > 64 {
        return None;
    }
    let fields = cp.specs.iter().map(Vec::len).max()?;
    if fields == 0 || fields > 16 {
        return None;
    }
    let mut out = format!(
        "enum {{NG_FIELDS={fields}}};\n{}",
        include_str!("typed_graph.c")
    );
    let mut tree = Tree {
        p,
        cp,
        all,
        bodies,
        serial: 0,
        remaining: 4096,
    };
    let body = tree.inline(cp.root_id, "(uintptr_t)nodes", &[], "result")?;
    writeln!(
        out,
        r#"
static __attribute__((noinline)) NgResult ng_run(VmState *vm, NgNode *nodes, uint32_t budget) {{
    NgNode local=nodes[0];
    NgNode *root=&local;
    uintptr_t result;
    {body}
    nodes[0]=local;
    return (NgResult){{result,budget}};
fail_:
    return NG_FAIL;
}}"#
    )
    .ok()?;
    Some(out)
}

// The entire tree shares a single failure edge. Limit expanded bytecode
// as well as depth, since a DAG can expand exponentially.
struct Tree<'a, 'v, 'b> {
    p: &'a Plan<'v, 'b>,
    cp: &'a CertPlan,
    all: &'a [Option<FuncAnalysis>],
    bodies: &'a BTreeMap<u32, Body>,
    serial: usize,
    remaining: usize,
}
impl Tree<'_, '_, '_> {
    fn inline(&mut self, id: u32, receiver: &str, args: &[u8], dest: &str) -> Option<String> {
        let fa = self.all[id as usize].as_ref()?;
        let body = &self.bodies[&id];
        let need = *self.p.batch_need.get(&id)?;
        if fa.meta.num_params > 2
            || !fa.handlers.is_empty()
            || fa.insts.len() != body.graph.len()
            || self.p.cyclic.contains(&id)
        {
            return None;
        }
        self.remaining = self.remaining.checked_sub(fa.insts.len())?;
        self.serial += 1;
        let scope = self.serial;
        let mut out = format!("{{uintptr_t self_{scope}={receiver},value_{scope};");
        if id != self.cp.root_id {
            out.push_str("budget--;")
        }
        for (k, r) in args.iter().enumerate() {
            write!(out, "uintptr_t arg_{scope}_{k}=r{r};").ok()?;
        }
        out.push('{');
        for r in 0..fa.meta.num_regs {
            let init = if r < fa.meta.num_params && (r as usize) < args.len() {
                format!("arg_{scope}_{r}")
            } else {
                "SV_UNDEFINED".into()
            };
            writeln!(out, "uintptr_t r{r}={init};").ok()?;
        }
        let mut loaded = BTreeMap::new();
        for (i, inst) in fa.insts.iter().enumerate() {
            let st = &body.graph[i];
            if !st.valid {
                return None;
            }
            if fa.label_pcs.contains(&inst.pc) {
                writeln!(out, "P{scope}_{}:;", inst.pc).ok()?
            }
            let code = self.instruction(fa, i, st, need, &mut loaded, scope)?;
            writeln!(out, "{{{code}}}").ok()?;
        }
        writeln!(out, "goto fail_;}}end_{scope}: {dest}=value_{scope};}}").ok()?;
        Some(out)
    }
}

fn class(mask: u32) -> Option<usize> {
    (mask.count_ones() == 1).then_some(mask.trailing_zeros() as usize)
}

impl Tree<'_, '_, '_> {
    fn instruction(
        &mut self,
        fa: &FuncAnalysis,
        i: usize,
        st: &Facts,
        need: u32,
        loaded: &mut BTreeMap<usize, u16>,
        scope: usize,
    ) -> Option<String> {
        let (p, cp) = (self.p, self.cp);
        let inst = &fa.insts[i];
        let op = inst.op;
        let jump = |target: usize| {
            if target > inst.pc {
                format!("goto P{scope}_{target};")
            } else {
                format!(
                    "{{if(__builtin_expect(--budget<={need}u,0)){{budget=ibex_aot_refill_fuel(vm,budget,{need}u);NG_CHECK(budget);}}goto P{scope}_{target};}}"
                )
            }
        };
        let int = |r: u8| {
            if st.ints.contains(&r) {
                String::new()
            } else {
                format!("NG_CHECK((r{r}&7u)==STAG_SMI);")
            }
        };
        let slot = |obj: u8, atom: u16, out: &mut String| {
            let c = class(st.receiver(obj, out)?)?;
            let k = p.slot(c, name(p.view, atom.into())?)?;
            cp.specs[c].get(k)?;
            Some(if c == cp.root_cls {
                format!("root->field[{k}]")
            } else {
                format!("((NgNode*)r{obj})->field[{k}]")
            })
        };
        let later = &self.bodies[&fa.fn_id].graph;
        let mut call = |obj: u8, dst: u8, atom: u16, args: &[u8]| -> Option<String> {
            let mut out = String::new();
            let mask = st.receiver(obj, &mut out)?;
            let nm = name(p.view, atom.into())?;
            let mut tag = format!("((NgNode*)r{obj})->cls");
            // A single immutable polymorphic link can carry its target's class
            // on the parent. Avoid a dependent read to dispatch the child.
            if mask.count_ones() > 1
                && i > 0
                && !fa.label_pcs.contains(&inst.pc)
                && let GetById {
                    obj: parent,
                    dst: child,
                    atom: field,
                    ..
                } = fa.insts[i - 1].op
                && child == obj
                && child != parent
                && let Some(c) = class(*st.objects.get(&parent).unwrap_or(&0) & !NULLISH)
                && let Some(n) = name(p.view, field.into())
                && let Some(k) = p.slot(c, n)
                && cp.specs[c].get(k) == Some(&FieldSpec::Mask(mask))
                && cp.specs[c]
                    .iter()
                    .filter(|x| matches!(x, FieldSpec::Mask(_)))
                    .count()
                    == 1
                && !p.writes.get(&cp.root_id)?.contains(n)
            {
                tag = format!("((NgNode*)r{parent})->tag");
            }

            let mut arms = bits(mask).peekable();
            while let Some(c) = arms.next() {
                let id = p.method(c, nm)?;
                if !cp.tree.contains(&id) {
                    return None;
                }
                if arms.peek().is_some() {
                    write!(out, "if({tag}=={c}u)").ok()?
                }
                out.push_str(&self.inline(id, &format!("r{obj}"), args, &format!("r{dst}"))?);
                if arms.peek().is_some() {
                    out.push_str("else ")
                }
            }

            Some(out)
        };
        let literal = |d: u8, x: i32| Some(format!("r{d}={}u;", smi(x)?));
        Some(match op {
            LoadThis(d) => format!("r{d}=self_{scope};"),
            LoadNull(d) => format!("r{d}=0;"),
            LoadUndef(d) => format!("r{d}=SV_UNDEFINED;"),
            LoadZero(d) => literal(d, 0)?,
            LoadI8 { dst, imm } => literal(dst, imm.into())?,
            LoadI32 { dst, imm } => literal(dst, imm)?,
            Mov { dst, src } => format!("r{dst}=r{src};"),
            GetGlobalById { dst, atom, .. } => {
                let v = p.consts.get(name(p.view, atom.into())?)?;
                if v & 7 != 4 {
                    return None;
                }
                format!("r{dst}={v}u;")
            }
            GetById { dst, obj, atom, .. } => {
                if let Some(at) = callee_site(fa, i, dst, obj) {
                    if dst == obj
                        || match fa.insts[at].op {
                            CallThis1 { a0, .. } => dst == a0,
                            CallThis2 { a0, a1, .. } => dst == a0 || dst == a1,
                            _ => true,
                        }
                    {
                        return None;
                    }
                    if fa.live_after[at].contains(dst)
                        && !crate::analyze::op_use_def(fa.insts[at].op, fa.meta.num_regs)
                            .1
                            .contains(dst)
                    {
                        return None;
                    }
                    // The method is selected before its arguments run. A
                    // narrower receiver at the call cannot prove that read.
                    let mut guard = String::new();
                    let mask = st.receiver(obj, &mut guard)?;
                    if *later[at].objects.get(&obj)? & !NULLISH != mask {
                        return None;
                    }
                    loaded.insert(at, atom);
                    guard
                } else {
                    let mut out = String::new();
                    let field = slot(obj, atom, &mut out)?;
                    format!("{out}r{dst}={field};")
                }
            }
            PutById { obj, val, atom, .. } => {
                let mut out = String::new();
                let field = slot(obj, atom, &mut out)?;
                format!("{out}{field}=r{val};")
            }
            GetByVal { dst, obj, key } => {
                let hole = if st.arrays.get(&obj)?.is_some() {
                    ""
                } else {
                    "NG_CHECK(x!=SV_EMPTY);"
                };
                format!(
                    "{}NgArray *a=(NgArray*)r{obj};uint32_t k=ty_int(r{key});NG_CHECK(k<a->length);uintptr_t x=a->elem[k];{hole}r{dst}=x;",
                    int(key)
                )
            }
            PutByVal { obj, key, val } if st.arrays.get(&obj) == Some(&None) => {
                format!(
                    "{}{}NgArray *a=(NgArray*)r{obj};uint32_t k=ty_int(r{key});NG_CHECK(k<a->length);a->elem[k]=r{val};if(k>=a->used)a->used=k+1;",
                    int(key),
                    int(val)
                )
            }
            CallProp0 { obj, dst, atom, .. } => call(obj, dst, atom, &[])?,
            CallProp1 {
                obj, dst, atom, a0, ..
            } => call(obj, dst, atom, &[a0])?,
            CallProp2 {
                obj,
                dst,
                atom,
                a0,
                a1,
                ..
            } => call(obj, dst, atom, &[a0, a1])?,
            CallThis1 {
                dst, this_r, a0, ..
            } => call(this_r, dst, *loaded.get(&i)?, &[a0])?,
            CallThis2 {
                dst,
                this_r,
                a0,
                a1,
                ..
            } => call(this_r, dst, *loaded.get(&i)?, &[a0, a1])?,
            AddI8N { dst, src, imm }
            | IncDec {
                dst,
                old: src,
                delta: imm,
            } => {
                format!(
                    "{}int32_t v;NG_CHECK(!__builtin_add_overflow((int32_t)r{src},{},&v));r{dst}=(uint32_t)v;",
                    int(src),
                    i32::from(imm) * 8
                )
            }
            Add { dst, a, b } => format!(
                "{}{}int32_t v;NG_CHECK(!__builtin_add_overflow((int32_t)r{a},(int32_t)r{b}-4,&v));r{dst}=(uint32_t)v;",
                int(a),
                int(b)
            ),
            BitAndI8N { dst, src, imm } => {
                format!("{}r{dst}=r{src}&{}u;", int(src), smi(imm.into())?)
            }
            ShrI8 { dst, src, imm } => format!(
                "{}r{dst}=((uint32_t)(ty_int(r{src})>>{}u)<<3)|STAG_SMI;",
                int(src),
                imm & 31
            ),
            BitAnd { dst, a, b } | BitOr { dst, a, b } | BitXor { dst, a, b } => {
                let sign = match op {
                    BitAnd { .. } => "&",
                    BitOr { .. } => "|",
                    _ => "^",
                };
                format!("{}{}r{dst}=(r{a}{sign}r{b})|STAG_SMI;", int(a), int(b))
            }
            Eq { dst, a, b } | Neq { dst, a, b } | Gt { dst, a, b } | Lt { dst, a, b } => {
                let sign = match op {
                    Eq { .. } => "==",
                    Neq { .. } => "!=",
                    Gt { .. } => ">",
                    _ => "<",
                };
                format!(
                    "{}{}r{dst}=((int32_t)r{a}{sign}(int32_t)r{b})?SV_TRUE:SV_FALSE;",
                    int(a),
                    int(b)
                )
            }
            Jmp { target } | Jmp32 { target } => jump(target),
            JLess { a, b, target } | JLessN { a, b, target } => format!(
                "{}{}if((int32_t)r{a}<(int32_t)r{b}){}",
                int(a),
                int(b),
                jump(target)
            ),
            IncAndJLessN { ra, rb, target } => format!(
                "{}{}int32_t v;NG_CHECK(!__builtin_add_overflow((int32_t)r{ra},8,&v));r{ra}=(uint32_t)v;if(v<(int32_t)r{rb}){}",
                int(ra),
                int(rb),
                jump(target)
            ),
            JTrue { cond, target } | JFalse { cond, target } if st.bools.contains(&cond) => {
                let v = if matches!(op, JTrue { .. }) {
                    "SV_TRUE"
                } else {
                    "SV_FALSE"
                };
                format!("if(r{cond}=={v}){}", jump(target))
            }
            JNullish { cond, target } | JNotNullish { cond, target } => {
                let test = if st.objects.get(&cond).is_some_and(|m| m & UNDEF_BIT == 0) {
                    format!("!r{cond}")
                } else {
                    format!("(!r{cond}||r{cond}==SV_UNDEFINED)")
                };
                let neg = if matches!(op, JNullish { .. }) {
                    ""
                } else {
                    "!"
                };
                format!("if({neg}({test})){}", jump(target))
            }
            Ret(r) => format!("value_{scope}=r{r};goto end_{scope};"),
            RetUndef => format!("value_{scope}=SV_UNDEFINED;goto end_{scope};"),
            _ => return None,
        })
    }
}
