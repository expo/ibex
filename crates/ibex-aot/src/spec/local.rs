//! Dynamically dispatched, confined higher-order computations.
//! @ref LLP 0033#8-local-closures — local cells, closures and arrays never escape.
use super::model::{AVal, Model};
use crate::analyze::{DecodedOp as D, FuncAnalysis};
use std::collections::BTreeSet;
use std::fmt::Write;

pub(super) fn candidates(m: &Model, compiled: &[bool], entry: u32) -> BTreeSet<u32> {
    m.analyses
        .iter()
        .flatten()
        .filter(|fa| {
            let id = fa.fn_id;
            id != entry
                && compiled.get(id as usize) == Some(&true)
                && supported(fa)
                && fa.meta.num_upvalues == 0
                && (1..=4).contains(&fa.meta.num_params)
                && fa
                    .insts
                    .iter()
                    .any(|i| matches!(i.op, D::NewClosure { .. } | D::NewClosure1 { .. }))
                && !fa
                    .insts
                    .iter()
                    .any(|i| matches!(i.op, D::PutGlobalById { .. } | D::LoadThis(_)))
                && fa
                    .insts
                    .iter()
                    .filter(|i| {
                        matches!(
                            i.op,
                            D::Call { .. }
                                | D::Call0 { .. }
                                | D::Call1 { .. }
                                | D::Call2 { .. }
                                | D::Call3 { .. }
                        )
                    })
                    .count()
                    >= 2
        })
        .map(|fa| fa.fn_id)
        .collect()
}

fn supported(fa: &FuncAnalysis) -> bool {
    fa.handlers.is_empty()
        && fa.meta.num_regs <= 64
        && fa.meta.num_params <= 16
        && fa.meta.flags
            & (ibex_bc::FUNC_FLAG_ASYNC
                | ibex_bc::FUNC_FLAG_GENERATOR
                | ibex_bc::FUNC_FLAG_CLASS_CTOR
                | ibex_bc::FUNC_FLAG_DERIVED_CTOR)
            == 0
        && crate::analyze::is_aot_eligible(fa)
        && fa.insts.iter().all(|i| match i.op {
            D::Call { base, argc, .. } | D::Construct { base, argc, .. } => {
                u16::from(base) + 2 + u16::from(argc) <= fa.meta.num_regs
            }
            _ => true,
        })
}

// These edges limit code size only. Every actual callee is checked by module and id.
fn reachable(m: &Model, roots: &BTreeSet<u32>) -> BTreeSet<u32> {
    let mut ids = BTreeSet::new();
    let mut todo: Vec<_> = roots.iter().copied().collect();
    while let Some(id) = todo.pop() {
        let Some(fa) = m.analyses.get(id as usize).and_then(Option::as_ref) else {
            continue;
        };
        if !supported(fa) || !ids.insert(id) {
            continue;
        }
        for inst in &fa.insts {
            match inst.op {
                D::NewClosure { fn_id, .. } | D::NewClosure1 { fn_id, .. } => {
                    todo.push(fn_id.into())
                }
                D::GetGlobalById { atom, .. } => {
                    todo.extend(m.fn_of(m.get(AVal::Obj(m.global), atom.into())))
                }
                _ => {}
            }
        }
    }
    ids
}

pub(super) fn emit(out: &mut String, m: &Model, p: &str, roots: &BTreeSet<u32>) {
    let ids = reachable(m, roots);
    let proto = m.sid("prototype").unwrap_or(u32::MAX);
    let push = m.sid("push").unwrap_or(u32::MAX);
    writeln!(out, "#define LC_PUSH {push}u").unwrap();
    writeln!(out, "#define LC_PROTO {proto}u").unwrap();
    out.push_str(include_str!("local.c"));
    for &id in &ids {
        let fa = m.analyses[id as usize].as_ref().unwrap();
        writeln!(
            out,
            "static __attribute__((noinline)) int lc_body_{id}(LC_ARGS) {{"
        )
        .unwrap();
        writeln!(
            out,
            "    uint64_t r[{}], tmp; int b;",
            fa.meta.num_regs.max(1)
        )
        .unwrap();
        writeln!(
            out,
            "    for(unsigned i=0;i<{};i++) r[i]=i<{} && i<n ? args[i] : ETAG_UNDEFINED;",
            fa.meta.num_regs, fa.meta.num_params
        )
        .unwrap();
        for i in &fa.insts {
            if fa.label_pcs.contains(&i.pc) {
                writeln!(out, "L{}: ;", i.pc).unwrap();
            }
            writeln!(out, "    {}", instruction(m, i.op, i.pc)).unwrap();
        }
        out.push_str("L_bail: return 0;\n}\n");
    }
    out.push_str("static int lc_dispatch(unsigned id, LC_ARGS) {\n switch(id) {\n");
    for &id in &ids {
        let fa = m.analyses[id as usize].as_ref().unwrap();
        let uv = fa.meta.num_upvalues;
        let ctor = fa.meta.flags & ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR == 0;
        writeln!(out," case {id}: return {} && (!cl ? {uv}==0 : cl->len=={uv}) && lc_body_{id}(cx,cl,self,n,args,res);",if ctor {"1"} else {"self==ETAG_UNDEFINED"}).unwrap();
    }
    out.push_str(" default: return 0; } }\n");
    for &id in roots {
        let params = m.analyses[id as usize].as_ref().unwrap().meta.num_params;
        writeln!(
            out,
            "static int {p}_spec_entry_{id}(VmState *vm, CallFrame *fp, uint64_t *out_ret) {{
    static _Thread_local LcProfile profile;
    if(profile.failures>=16 || fp->argc!={params}) return 0;
    return lc_entry(vm,fp,{id},out_ret,&profile);
}}"
        )
        .unwrap();
    }
}

fn instruction(m: &Model, op: D, pc: usize) -> String {
    use D::*;
    let jump = |cond: String| {
        let target = op.jump_target().unwrap();
        let tick = if target <= pc { "LC_TICK();" } else { "" };
        format!("if({cond}) {{ {tick} goto L{target}; }}")
    };
    let call = |d: u8, f: u8, args: &[u8]| {
        let list = args
            .iter()
            .map(|x| format!("r[{x}]"))
            .collect::<Vec<_>>()
            .join(",");
        let ptr = if list.is_empty() {
            "NULL".into()
        } else {
            format!("(uint64_t[]){{{list}}}")
        };
        format!(
            "LC(lc_call(cx,r[{f}],ETAG_UNDEFINED,{}, {ptr},0,&r[{d}]));",
            args.len()
        )
    };
    match op {
        Ret(r) => format!("*res=r[{r}]; return 1;"),
        RetUndef => "*res=ETAG_UNDEFINED; return 1;".into(),
        Mov { dst, src } => format!("r[{dst}]=r[{src}];"),
        LoadUndef(d) => format!("r[{d}]=ETAG_UNDEFINED;"),
        LoadNull(d) => format!("r[{d}]=ETAG_NULL;"),
        LoadTrue(d) => format!("r[{d}]=ETAG_TRUE;"),
        LoadFalse(d) => format!("r[{d}]=ETAG_FALSE;"),
        LoadZero(d) => format!("r[{d}]=0;"),
        LoadI8 { dst, imm } => format!("r[{dst}]=f64_to_u64({imm});"),
        LoadI32 { dst, imm } => format!("r[{dst}]=f64_to_u64({imm});"),
        LoadThis(d) => format!("LC(self!=ETAG_UNDEFINED); r[{d}]=self;"),
        LoadStr { dst, sid } => format!(
            "LC(cx->vm->mod_strings[{sid}]); r[{dst}]=PTAG_STRING | cx->vm->mod_strings[{sid}];"
        ),
        Add { dst, a, b }
        | AddN { dst, a, b }
        | Sub { dst, a, b }
        | SubN { dst, a, b }
        | Mul { dst, a, b }
        | MulN { dst, a, b }
        | Lt { dst, a, b }
        | Ge { dst, a, b } => {
            let sym = match op {
                Add { .. } | AddN { .. } => "+",
                Sub { .. } | SubN { .. } => "-",
                Lt { .. } => "<",
                Ge { .. } => ">=",
                _ => "*",
            };
            let wrap = if matches!(op, Lt { .. } | Ge { .. }) {
                "ETAG_BOOL | "
            } else {
                "f64_to_u64"
            };
            format!("LC_NUM({a}); LC_NUM({b}); r[{dst}]={wrap}(LC_D({a}) {sym} LC_D({b}));")
        }
        IncDec {
            dst,
            old: src,
            delta: imm,
        }
        | AddI8N { dst, src, imm } => {
            format!("LC_NUM({src}); r[{dst}]=f64_to_u64(LC_D({src})+({imm}));")
        }
        StrictEq { dst, a, b } | Eq { dst, a, b } => format!(
            "LC(lc_equal(cx,r[{a}],r[{b}],{},&b)); r[{dst}]=ETAG_BOOL|b;",
            u8::from(matches!(op, Eq { .. }))
        ),
        Jmp { .. } | Jmp32 { .. } => jump("1".into()),
        JTrue { cond, .. } | JFalse { cond, .. } => jump(format!(
            "{}lc_truth(cx,r[{cond}])",
            if matches!(op, JTrue { .. }) { "" } else { "!" }
        )),
        JLess { a, b, .. } | JLessN { a, b, .. } | JLeN { a, b, .. } => {
            let sym = if matches!(op, JLeN { .. }) { "<=" } else { "<" };
            format!(
                "LC_NUM({a}); LC_NUM({b}); {}",
                jump(format!("LC_D({a}) {sym} LC_D({b})"))
            )
        }
        JStrictEq { a, b, .. } | JStrictNeq { a, b, .. } => format!(
            "LC(lc_equal(cx,r[{a}],r[{b}],0,&b)); {}",
            jump(if matches!(op, JStrictEq { .. }) {
                "b".into()
            } else {
                "!b".into()
            })
        ),
        JStrictEqI8 { a, imm, .. } | JStrictNeqI8 { a, imm, .. } => format!(
            "LC_NUM({a}); {}",
            jump(format!(
                "LC_D({a}) {} {imm}",
                if matches!(op, JStrictEqI8 { .. }) {
                    "=="
                } else {
                    "!="
                }
            ))
        ),
        GetGlobalById { dst, atom, .. } => {
            format!("LC(lc_read(cx,PTAG_OBJECT|cx->vm->global_obj,{atom},1,&r[{dst}]));")
        }
        GetById { dst, obj, atom, .. } => format!(
            "LC(lc_field(cx,r[{obj}],{},&r[{dst}],0));",
            m.canon(atom.into())
        ),
        PutById { obj, val, atom, .. } => format!(
            "LC(lc_field(cx,r[{obj}],{},&r[{val}],1));",
            m.canon(atom.into())
        ),
        GetByVal { dst, obj, key } => format!("LC(lc_at(cx,r[{obj}],r[{key}],&r[{dst}],0));"),
        PutByVal { obj, key, val } => format!("LC(lc_at(cx,r[{obj}],r[{key}],&r[{val}],1));"),
        GetByIdx { dst, obj, idx } => {
            format!("LC(lc_at(cx,r[{obj}],f64_to_u64({idx}),&r[{dst}],0));")
        }
        PutByIdx { obj, val, idx } => {
            format!("LC(lc_at(cx,r[{obj}],f64_to_u64({idx}),&r[{val}],1));")
        }
        GetLength { dst, obj } => format!("LC(lc_length(cx,r[{obj}],&r[{dst}]));"),
        NewArray { dst, cap } => format!("LC(lc_array(cx,{cap},0,NULL,&r[{dst}]));"),
        NewRestArray { dst, start } => format!(
            "LC(lc_array(cx,n>{start}?n-{start}:0,n>{start}?n-{start}:0,n>{start}?args+{start}:NULL,&r[{dst}]));"
        ),
        ArrayPush { arr, val } => format!("LC(lc_push(cx,r[{arr}],r[{val}],&tmp));"),
        NewCell { dst, src } => format!("LC(lc_new(cx,LC_CELL,1,0,r[{src}],&r[{dst}]));"),
        LoadCell { dst, cell } => format!("LC(lc_slot(cx,r[{cell}],LC_CELL,0,&r[{dst}],0));"),
        StoreCell { cell, val } => format!("LC(lc_slot(cx,r[{cell}],LC_CELL,0,&r[{val}],1));"),
        NewClosure { dst, fn_id, nuv } => {
            format!("LC(lc_new(cx,LC_FN,{nuv},{fn_id},ETAG_UNDEFINED,&r[{dst}]));")
        }
        NewClosure1 { dst, fn_id, uv } => {
            format!("LC(lc_new(cx,LC_FN,1,{fn_id},r[{uv}],&r[{dst}]));")
        }
        SetClosureUpval { cl, idx, val } => {
            format!("LC(lc_slot(cx,r[{cl}],LC_FN,{idx},&r[{val}],1));")
        }
        GetUpval { dst, idx } => format!("LC(cl && cl->len>{idx}); r[{dst}]=cl->data[{idx}];"),
        GetUpvals { dst, start, count } => format!(
            "LC(cl && cl->len>={start}+{count}); memcpy(&r[{dst}],cl->data+{start},{count}*8);"
        ),
        InstanceOf { dst, lhs, rhs } => format!("LC(lc_instance(cx,r[{lhs}],r[{rhs}],&r[{dst}]));"),
        // TagArgumentsObj copies the indexed entries of the rest array.
        CallBuiltin {
            dst,
            bid: 502,
            base,
            argc: 1,
        } => format!("LC(lc_arguments(cx,r[{base}],&r[{dst}]));"),
        Call0 { dst, callee } => call(dst, callee, &[]),
        Call1 { dst, callee, a0 } => call(dst, callee, &[a0]),
        Call2 {
            dst,
            callee,
            a0,
            a1,
        } => call(dst, callee, &[a0, a1]),
        Call3 {
            dst,
            callee,
            a0,
            a1,
            a2,
        } => call(dst, callee, &[a0, a1, a2]),
        CallThis1 {
            dst,
            callee,
            this_r,
            a0,
        } => format!("LC(lc_call(cx,r[{callee}],r[{this_r}],1,&r[{a0}],0,&r[{dst}]));"),
        Call { dst, base, argc } | Construct { dst, base, argc } => format!(
            "LC(lc_call(cx,r[{base}],r[{base}+1],{argc},r+{base}+2,{},&r[{dst}]));",
            u8::from(matches!(op, Construct { .. }))
        ),
        _ => "SPEC_BAIL;".into(),
    }
}
