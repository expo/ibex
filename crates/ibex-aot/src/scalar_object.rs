//! @ref LLP 0004#property-loops-2026-12-12 — keep a numeric factory result
//! in local doubles until the last pure reader, without publishing a receiver.
use crate::analyze::{DecodedOp::*, FuncAnalysis};
use crate::emit::EmitCtx;
use crate::emit::emit_call::method_wrapper::{guard_closure, method_atom_within};
use std::collections::BTreeMap;
use std::fmt::Write;

#[path = "record_region.rs"]
mod record_region;

fn simple(f: &FuncAnalysis, n: u16) -> bool {
    f.meta.flags == 0
        && f.meta.num_params == n
        && f.meta.num_regs <= 24
        && f.insts.len() <= 48
        && !f.has_loops
        && f.handlers.is_empty()
}

fn producer(f: &FuncAnalysis, materialize: bool) -> Option<(String, u8)> {
    factory(f, materialize, None)
}

fn factory(f: &FuncAnalysis, materialize: bool, input: Option<u8>) -> Option<(String, u8)> {
    // A virtual receiver is consumed by a unary factory, whereas a
    // virtual argument belongs to a binary factory.
    let unary = !materialize && input.is_some() && f.meta.num_params == 1;
    if !simple(f, if unary { 1 } else { 2 }) {
        return None;
    }
    let mut body = String::new();
    let mut code = &f.insts[..];
    if unary {
        let LoadThis(r) = code.first()?.op else {
            return None;
        };
        if r == 0 || Some(r) != input {
            return None;
        }
        code = &code[1..];
    }
    // Skip a throwing guard only along its actual truthy edge.
    if !unary
        && let [a, b, ..] = code
        && let JFalse {
            cond: x,
            target: fail,
        } = a.op
        && let JTrue {
            cond: y,
            target: ok,
        } = b.op
        && x < 2
        && y < 2
        && fail == code.get(2)?.pc
    {
        let start = *f.pc_to_idx.get(&ok)?;
        if start <= 2 {
            return None;
        }
        writeln!(
            body,
            "        if (!inline_truthy(vm,cage,t[{x}]) || !inline_truthy(vm,cage,t[{y}])) break;"
        )
        .ok()?;
        code = &code[start..];
    }
    let [all @ .., ret] = code else {
        return None;
    };
    let index = all.iter().position(|i| matches!(i.op, Construct { .. }))?;
    let ctor = &all[index];
    let Construct {
        base,
        dst,
        argc: argc @ 2..=4,
    } = ctor.op
    else {
        return None;
    };
    if !matches!(ret.op, Ret(r) if r == dst) || usize::from(base) + 2 + usize::from(argc) > 24 {
        return None;
    }
    // The producer has a straight-line body and no observable writes.
    // Carry a numeric proof only until the register is redefined.
    let mut numbers = crate::analyze::RegSet::EMPTY;
    for (pos, i) in all.iter().enumerate() {
        let inputs = numbers;
        numbers = numbers.difference(crate::analyze::op_use_def(i.op, f.meta.num_regs).1);
        if pos > index
            && crate::analyze::op_use_def(i.op, f.meta.num_regs)
                .1
                .contains(dst)
        {
            return None;
        }
        if let Some(arg) = input {
            let (uses, defs) = crate::analyze::op_use_def(i.op, f.meta.num_regs);
            if defs.contains(arg) {
                return None;
            }
            if uses.contains(arg) {
                let GetById {
                    dst: d, obj, atom, ..
                } = i.op
                else {
                    return None;
                };
                if obj != arg {
                    return None;
                }
                writeln!(
                    body,
                    "        {{ uint32_t slot=aot_record_slot(input_shape,{atom}u);
          if (slot>=count) break;
          t[{d}]=f64_to_u64(input_fields[slot]); }}"
                )
                .ok()?;
                numbers.insert(d);
                continue;
            }
        }
        if !materialize
            && pos > index
            && crate::analyze::op_use_def(i.op, f.meta.num_regs)
                .0
                .contains(dst)
            && !matches!(i.op,PutById{obj,val,..} if obj==dst && val!=dst)
        {
            return None;
        }
        match i.op {
            Construct { .. } if pos == index && !materialize => writeln!(
                body,
                "        uint64_t shape;
        int valid=SCALAR_CTOR(vm,cage,t[{base}],t+{base}+2,{argc},-1,&shape);
        if (valid!=2) break;
        for (unsigned j=0;j<{argc};++j) {{
            uint64_t bits=t[{base}+2+j];
            fields[j]=!(bits<<1) || (bits<<1)>UINT64_C(0xffe0000000000000) ? 0.0 : u64_to_f64(bits);
        }}"
            ),
            PutById {obj,val,atom,..} if !materialize && pos>index && obj==dst => writeln!(body,
                "        {{ uint32_t slot=aot_record_slot(shape,{atom}u);
          if (slot>={argc}u || t[{val}]>=FIRST_TAG_BITS) break;
          fields[slot]=u64_to_f64(t[{val}]); }}"),
            Construct { .. } if pos == index => writeln!(body,
                "        if (SCALAR_CTOR(vm,cage,t[{base}],t+{base}+2,{argc},2,&t[{dst}])!=2) break;"),
            Neg{dst,src} if inputs.contains(src) => {
                numbers.insert(dst);
                writeln!(body,"        t[{dst}]=f64_to_u64(-u64_to_f64(t[{src}]));")
            }
            LoadZero(r) => writeln!(body,"        t[{r}]=0;"),
            PutById {obj,val,ic,..} if pos>index && obj==dst => writeln!(body,
                "        {{ uint8_t *o=cage+(uint32_t)t[{dst}]; uint32_t sv;
          uint32_t slot=aot_scalar_slot(&p[{ic}],rd_u32(o+4));
          if (slot>={argc}u || t[{val}]>=FIRST_TAG_BITS || !try_pack_sv_fast(vm,cage,t[{val}],&sv)) break;
          memcpy(o+OFF_OBJ_SLOTS+4u*slot,&sv,4); }}"),
            LoadUndef(r)=>writeln!(body,"        t[{r}]=ETAG_UNDEFINED;"),
            GetGlobalById{dst,ic,..}=>writeln!(body,"        if (!aot_scalar_object(cage,PTAG_OBJECT|vm->global_obj,&p[{ic}],&t[{dst}])) break;"),
            GetById{dst,obj,ic,..}=>{
                let consumer = all[pos+1..].iter().find(|op| {
                    let (uses,defs)=crate::analyze::op_use_def(op.op,f.meta.num_regs);
                    uses.contains(dst) || defs.contains(dst)
                });
                let (read, mode) = match consumer.map(|i|i.op) {
                    Some(Add{a,b,..}|Sub{a,b,..}|Mul{a,b,..}|Div{a,b,..}) if a==dst || b==dst => {
                        numbers.insert(dst);
                        ("aot_scalar_read", ",1")
                    }
                    Some(GetById{obj,..}) if obj==dst => ("aot_scalar_object", ""),
                    Some(Construct{base,..}) if base==dst => ("aot_scalar_object", ""),
                    _ => ("aot_scalar_read", ",0"),
                };
                writeln!(body,"        if (!{read}(cage,t[{obj}],&p[{ic}],&t[{dst}]{mode})) break;")
            }
            Add{dst,a,b}|Sub{dst,a,b}|Mul{dst,a,b}|Div{dst,a,b}=>{
                let sign=match i.op {Add{..}=>"+",Sub{..}=>"-",Mul{..}=>"*",_=>"/"};
                for arg in [a,b] {
                    if !inputs.contains(arg) {
                        writeln!(body,"        if (t[{arg}]>=FIRST_TAG_BITS) break;").ok()?;
                    }
                }
                numbers.insert(dst);
                writeln!(body,"        t[{dst}]=f64_to_u64(u64_to_f64(t[{a}]) {sign} u64_to_f64(t[{b}]));")
            }
            _=>return None,
        }.ok()?;
    }
    if materialize {
        writeln!(body, "        *result=t[{dst}]; return 1;").ok()?;
        return Some((body, argc));
    }
    Some((body, argc))
}

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Unknown,
    Receiver,
    Argument,
    Number,
}

// Run the same reader on two inputs. Either a virtual receiver sees an
// external argument and itself, or a real receiver sees two virtual arguments.
// Slot positions come from the live PIC.
fn reader(f: &FuncAnalysis, count: u8, paired_args: bool) -> Option<String> {
    if !simple(f, 1) {
        return None;
    }
    use Source::*;
    let mut regs = [Unknown; 24];
    regs[0] = Argument;
    let mut out = String::new();
    for i in &f.insts {
        match i.op {
            LoadThis(r) => regs[r as usize] = Receiver,
            GetById { dst, obj, ic, atom } => {
                let from = regs[obj as usize];
                if !matches!(from, Receiver | Argument) {
                    return None;
                }
                if paired_args && from == Receiver {
                    writeln!(
                        out,
                        "        {{ uint64_t value;
          if (!aot_scalar_read(cage,other,&q[{ic}],&value,1)) break;
          x[{dst}]=y[{dst}]=u64_to_f64(value); }}"
                    )
                    .ok()?;
                    regs[dst as usize] = Number;
                    continue;
                }
                writeln!(
                    out,
                    "        {{ uint32_t slot=aot_record_slot(shape,{atom}u);
          if (slot>={count}u) break;
          y[{dst}]=fields[slot];"
                )
                .ok()?;
                if paired_args {
                    writeln!(out, "          x[{dst}]=input_fields[slot]; }}").ok()?;
                } else if from == Argument {
                    writeln!(
                        out,
                        "          uint64_t value;
          if (!aot_scalar_value(cage,rd_u32(record+OFF_OBJ_SLOTS+4u*slot),&value,1)) break;
          x[{dst}]=u64_to_f64(value); }}"
                    )
                    .ok()?;
                } else {
                    writeln!(out, "          x[{dst}]=y[{dst}]; }}").ok()?;
                }
                regs[dst as usize] = Number;
            }
            Add { dst, a, b } | Sub { dst, a, b } | Mul { dst, a, b } | Div { dst, a, b } => {
                if regs[a as usize] != Number || regs[b as usize] != Number {
                    return None;
                }
                let sign = match i.op {
                    Add { .. } => "+",
                    Sub { .. } => "-",
                    Mul { .. } => "*",
                    _ => "/",
                };
                writeln!(
                    out,
                    "        x[{dst}]=x[{a}] {sign} x[{b}]; y[{dst}]=y[{a}] {sign} y[{b}];"
                )
                .ok()?;
                regs[dst as usize] = Number;
            }
            Ret(r) if regs[r as usize] == Number => {
                writeln!(
                    out,
                    "        first=f64_to_u64(x[{r}]); second=f64_to_u64(y[{r}]);"
                )
                .ok()?;
                return Some(out);
            }
            _ => return None,
        }
    }
    None
}

pub(crate) fn at(ctx: &EmitCtx<'_>, idx: usize) -> Option<(String, usize)> {
    let fa = ctx.fa;
    if !fa.handlers.is_empty() || ctx.hints.dispatch_ctor_set.is_empty() {
        return None;
    }
    if matches!(fa.insts[idx].op, Construct { .. }) {
        return paired_arguments(ctx, idx);
    }
    if ctx.hints.factories.is_empty() {
        return None;
    }
    if fa.has_loops && !ctx.frame_backed && matches!(fa.insts[idx].op,CallProp1{..}) {
        return record_region::filter(ctx,idx);
    }
    if !ctx.frame_backed
        && (matches!(fa.insts[idx].op, GetGlobalById { .. })
            || (fa.has_loops
                && fa.label_pcs.contains(&fa.insts[idx].pc)
                && matches!(fa.insts[idx].op, GetById { .. })))
        && let Some(plan) = record_region::at(ctx, idx)
    {
        return Some(plan);
    }
    if matches!(fa.insts[idx].op, GetGlobalById { .. }) {
        return factory_path(ctx, idx);
    }
    let (tmp, a0, a1) = match fa.insts[idx].op {
        CallThis2 { dst, a0, a1, .. } | CallProp2 { dst, a0, a1, .. } => (dst, a0, a1),
        _ => return None,
    };
    if matches!(fa.insts.get(idx + 1)?.op, CallThis2 { .. }) {
        return chain(ctx, idx, tmp, a0, a1);
    }
    if !matches!(fa.insts.get(idx + 1)?.op, GetById { .. } | CallProp0 { .. }) {
        return None;
    }
    let name = method_atom_within(fa, idx, 24)?;
    let (prod, (body, n)) = ctx
        .hints
        .factories
        .get(&u32::from(name))?
        .iter()
        .find_map(|&id| {
            // Prefer a direct constructor result over a sequence of field
            // writes when several unrelated methods share an atom.
            let f = ctx.hints.analyses[id as usize].as_ref()?;
            if f.insts.iter().any(|i| matches!(i.op, PutById { .. })) {
                return None;
            }
            producer(f, false).map(|p| (id, p))
        })?;
    let mut out = String::from("    do { /* scalar numeric receiver */\n");
    writeln!(
        out,
        "        if (vm->gc_stress || budget<=7u || vm->fuel_remaining_u64!=UINT64_MAX ||
            vm->aot_depth>=61u || vm->frames_end-fp<=3 ||
            (size_t)(vm->reg_stack_end-(fp->regs+fp->num_regs))<72u) break;"
    )
    .ok()?;
    guard_factory(&mut out, ctx, idx, prod)?;
    writeln!(
        out,
        "        double fields[{n}];
        const Pic4 *p=vm->funcs[{prod}].ics;
        uint64_t t[24]; for (unsigned j=0;j<24;++j) t[j]=ETAG_UNDEFINED;
        t[0]=r{a0}; t[1]=r{a1};
        if (!p) break;"
    )
    .ok()?;
    out.push_str(&body.replace("SCALAR_CTOR", &format!("{}_forward", ctx.prefix)));
    if matches!(fa.insts[idx + 1].op, CallProp0 { .. }) {
        transform(ctx, idx, tmp, &mut out, n)?;
        return Some((out, 1));
    }
    let code = fa.insts.get(idx..idx + 5)?;
    let GetById {
        dst: m,
        obj,
        atom,
        ic,
    } = code[1].op
    else {
        return None;
    };
    let GetById {
        dst: v,
        obj: arg,
        ic: arg_ic,
        ..
    } = code[2].op
    else {
        return None;
    };
    let CallThis1 {
        dst: d1,
        callee: method,
        this_r,
        a0: rhs,
    } = code[3].op
    else {
        return None;
    };
    let CallProp1 {
        dst: d2,
        obj: o,
        a0: self_arg,
        atom: key,
        ..
    } = code[4].op
    else {
        return None;
    };
    let live = fa.live_after[idx + 4];
    if [obj, this_r, o, self_arg] != [tmp; 4]
        || key != atom
        || m != method
        || rhs != v
        || [tmp, m].contains(&arg)
        || [tmp, m, v]
            .iter()
            .any(|&r| live.contains(r) && r != d1 && r != d2)
        || tmp == m
        || tmp == v
        || m == v
        || d1 == tmp
        || d1 == d2
    {
        return None;
    }
    if code[1..].iter().any(|i| fa.label_pcs.contains(&i.pc)) {
        return None;
    }
    let (read, math) = ctx.hints.analyses.iter().flatten().find_map(|f| {
        (f.meta.name_str == u32::from(atom)).then(|| reader(f, n, false).map(|p| (f.fn_id, p)))?
    })?;
    // The verified reader only loads data and computes numbers. The same
    // inherited method is still present for the second call. A real argument
    // with the virtual receiver's shape shares its field positions.
    writeln!(out,"        uint64_t fn,other,first,second; uint32_t holder;
        if (!aot_loop_method(vm,cage,&ics[{ic}],(uint32_t)shape,&fn,&holder) ||
            !aot_scalar_object(cage,r{arg},&ics[{arg_ic}],&other)) break;
        const uint8_t *record=cage+(uint32_t)other;
        uint64_t hdr; memcpy(&hdr,record,8);
        if ((uint8_t)hdr!=CELL_OBJECT || (uint32_t)(hdr>>32)!=(uint32_t)shape || (uint16_t)(hdr>>16)<{n}u) break;").ok()?;
    guard_closure(&mut out, "fn", ctx.prefix, read);
    writeln!(out, "        double x[24],y[24];").ok()?;
    out.push_str(&math);
    for j in 0..ctx.cse.num_slots {
        writeln!(out, "        _cse_hdr_{j}=0;").ok()?;
    }
    writeln!(
        out,
        "        r{d1}=first; r{d2}=second; budget-=5u; goto scalar_done_{idx};
    }} while (0);"
    )
    .ok()?;
    Some((out, 4))
}

// Fuse a fresh receiver and its derived object when their last uses are
// arguments to the same numeric reader. No writes or calls may become
// visible until the complete sequence, including both prototypes, passes.
fn paired_arguments(ctx: &EmitCtx<'_>, idx: usize) -> Option<(String, usize)> {
    let fa = ctx.fa;
    let code = fa.insts.get(idx..idx + 8)?;
    let Construct {
        dst: u,
        base,
        argc: n @ 2..=4,
    } = code[0].op
    else {
        return None;
    };
    let GetById {
        dst: m,
        obj,
        atom,
        ic,
    } = code[1].op
    else {
        return None;
    };
    let GetById {
        dst: a,
        obj: source,
        ic: ai,
        ..
    } = code[2].op
    else {
        return None;
    };
    let CallThis1 {
        dst: v,
        callee,
        this_r,
        a0,
    } = code[3].op
    else {
        return None;
    };
    let GetById {
        dst: b,
        obj: parent,
        atom: key,
        ic: bi,
    } = code[4].op
    else {
        return None;
    };
    let CallProp1 {
        dst: d1,
        obj: r1,
        a0: x,
        atom: name,
        ic: ri,
    } = code[5].op
    else {
        return None;
    };
    let GetById {
        dst: b2,
        obj: parent2,
        atom: key2,
        ..
    } = code[6].op
    else {
        return None;
    };
    let CallProp1 {
        dst: d2,
        obj: r2,
        a0: y,
        atom: name2,
        ..
    } = code[7].op
    else {
        return None;
    };
    let temps = [u, m, a, v, b, d1, d2];
    if [obj, this_r, x] != [u; 3]
        || [callee, a0, y] != [m, a, v]
        || [b2, r1, r2] != [b; 3]
        || parent != parent2
        || key != key2
        || name != name2
        || [u, m].contains(&source)
        || temps[..6].contains(&parent)
        || temps
            .iter()
            .enumerate()
            .any(|(i, r)| temps[..i].contains(r))
        || temps[..5]
            .iter()
            .any(|&r| fa.live_after[idx + 7].contains(r))
        || code[1..].iter().any(|i| fa.label_pcs.contains(&i.pc))
    {
        return None;
    }
    let (prod, body) = ctx.hints.analyses.iter().flatten().find_map(|f| {
        if f.meta.name_str != u32::from(atom) || f.meta.num_params != 1 {
            return None;
        }
        let LoadThis(r) = f.insts.first()?.op else {
            return None;
        };
        let (body, width) = factory(f, false, Some(r))?;
        (width == n).then_some((f.fn_id, body))
    })?;
    let (read, math) = ctx.hints.analyses.iter().flatten().find_map(|f| {
        (f.meta.name_str == u32::from(name)).then(|| reader(f, n, true).map(|p| (f.fn_id, p)))?
    })?;
    let args = (0..n)
        .map(|i| format!("r{}", usize::from(base) + 2 + usize::from(i)))
        .collect::<Vec<_>>()
        .join(",");
    let prefix = ctx.prefix;
    let mut out = format!(
        "    do {{ /* paired scalar arguments */
        if (vm->gc_stress || budget<=7u || vm->fuel_remaining_u64!=UINT64_MAX ||
            vm->aot_depth>=61u || vm->frames_end-fp<=3 ||
            (size_t)(vm->reg_stack_end-(fp->regs+fp->num_regs))<72u) break;
        uint64_t input_shape,args[{n}]={{{args}}},fn,other,first,second;
        uint32_t holder,sv,count={n};
        if ({prefix}_forward(vm,cage,r{base},args,{n},-1,&input_shape)!=2 ||
            !aot_loop_method(vm,cage,&ics[{ic}],(uint32_t)input_shape,&fn,&holder) ||
            !aot_scalar_object(cage,r{parent},&ics[{bi}],&other) ||
            !aot_proto_method(vm,cage,(uint32_t)other,&ics[{ri}],&sv)) break;
        uint64_t method=PTAG_OBJECT|sv;
"
    );
    guard_closure(&mut out, "fn", prefix, prod);
    guard_closure(&mut out, "method", prefix, read);
    writeln!(out,"        const Pic4 *p=vm->funcs[{prod}].ics,*q=vm->funcs[{read}].ics;
        uint64_t t[24]; for(unsigned j=0;j<24;++j) t[j]=ETAG_UNDEFINED;
        if(!p || !q || !aot_scalar_object(cage,r{source},&ics[{ai}],&t[0])) break;
        double input_fields[{n}],fields[{n}],x[24],y[24];
        for(unsigned j=0;j<{n};++j) {{
            uint64_t bits=args[j];
            input_fields[j]=!(bits<<1) || (bits<<1)>UINT64_C(0xffe0000000000000) ? 0.0 : u64_to_f64(bits);
        }}").ok()?;
    out.push_str(&body.replace("SCALAR_CTOR", &format!("{prefix}_forward")));
    out.push_str("        if (shape!=input_shape) break;\n");
    out.push_str(&math);
    for j in 0..ctx.cse.num_slots {
        writeln!(out, "        _cse_hdr_{j}=0;").ok()?;
    }
    writeln!(
        out,
        "        r{d1}=first; r{d2}=second; budget-=7u; goto scalar_done_{idx};
    }} while (0);"
    )
    .ok()?;
    Some((out, 7))
}

// A factory whose result escapes still needs a real object. Keep it private
// until every subsequent own numeric store has passed its cache checks.
pub(crate) fn factories(out: &mut String, prefix: &str, analyses: &[Option<FuncAnalysis>]) {
    let _=writeln!(out,"static __attribute__((noinline, unused)) int {prefix}_factory_path(VmState *vm,const uint8_t *cage,const Pic4 *p,uint32_t n,uint64_t *values) {{
    if (vm->gc_stress || vm->fuel_remaining_u64!=UINT64_MAX) return 0;
    uint64_t obj = PTAG_OBJECT | vm->global_obj;
    for (uint32_t j=0;j<n;++j) {{
        if (cage[(uint32_t)obj]==CELL_CLOSURE) {{
            uint32_t props=rd_u32(cage+(uint32_t)obj+16);
            if (!props) return 0;
            obj=PTAG_OBJECT|props;
        }}
        if (!aot_scalar_object(cage,obj,&p[j],&obj)) return 0;
        values[j]=obj;
    }}
    return 1;
}}");
    for f in analyses.iter().flatten() {
        let Some((body, _)) = producer(f, true) else {
            continue;
        };
        let id = f.fn_id;
        // Share one native entry per role across all adjacent call sites.
        if let Some((raw, _)) = producer(f, false) {
            let raw = raw.replace("SCALAR_CTOR", &format!("{prefix}_forward"));
            let _=writeln!(out,"static __attribute__((noinline, unused)) int {prefix}_produce_{id}(VmState *vm,uint8_t *cage,uint64_t a,uint64_t b,double *fields,uint64_t *out_shape) {{
    do {{
        const Pic4 *p=vm->funcs[{id}].ics;
        if (!p) break;
        uint64_t t[24]; for (unsigned j=0;j<24;++j) t[j]=ETAG_UNDEFINED;
        t[0]=a; t[1]=b;
{raw}
        *out_shape=shape; return 1;
    }} while (0);
    return 0;
}}");
        }
        for arg in 0..2 {
            let Some((raw, _)) = factory(f, true, Some(arg)) else {
                continue;
            };
            let other = 1 - arg;
            let raw = raw.replace("SCALAR_CTOR", &format!("{prefix}_forward"));
            let _=writeln!(out,"static __attribute__((noinline, unused)) int {prefix}_consume_{id}_{arg}(VmState *vm,uint8_t *cage,uint64_t a,const double *input_fields,uint64_t input_shape,uint32_t count,uint64_t *result) {{
    uint32_t saved=vm->nursery_ptr;
    do {{
        const Pic4 *p=vm->funcs[{id}].ics;
        if (!p) break;
        uint64_t t[24]; for (unsigned j=0;j<24;++j) t[j]=ETAG_UNDEFINED;
        t[{other}]=a; t[{arg}]=ETAG_TRUE;
{raw}
    }} while (0);
    vm->nursery_ptr=saved;
    return 0;
}}");
        }
        let body = body.replace("SCALAR_CTOR", &format!("{prefix}_forward"));
        let _=writeln!(out,"static int {prefix}_factory_{id}(VmState *vm,uint8_t *cage,uint64_t a,uint64_t b,uint64_t *result) {{
    uint32_t saved=vm->nursery_ptr;
    do {{
        const Pic4 *p=vm->funcs[{id}].ics;
        if (!p) break;
        uint64_t t[24]; for (unsigned j=0;j<24;++j) t[j]=ETAG_UNDEFINED;
        t[0]=a; t[1]=b;
{body}
    }} while (0);
    vm->nursery_ptr=saved;
    return 0;
}}");
    }
}

pub(crate) fn targets(analyses: &[Option<FuncAnalysis>]) -> BTreeMap<u32, Vec<u32>> {
    let mut ids = BTreeMap::<u32, Vec<u32>>::new();
    if crate::forward_ctor::supports_scalar(analyses) {
        for f in analyses
            .iter()
            .flatten()
            .filter(|f| producer(f, true).is_some())
        {
            ids.entry(f.meta.name_str).or_default().push(f.fn_id);
        }
    }
    ids
}

pub(crate) fn factory_call(ctx: &EmitCtx<'_>, site: usize, dst: u8, args: &[u8]) -> Option<String> {
    let [a, b] = args else { return None };
    if ctx.hints.factories.is_empty() || ctx.hints.dispatch_ctor_set.is_empty() {
        return None;
    }
    // Nested calls preparing the arguments can separate the factory from
    // its original load. Only the live callee guard authorizes dispatch.
    let name = method_atom_within(ctx.fa, site, 24)?;
    let mut out = String::new();
    for &id in ctx.hints.factories.get(&u32::from(name))?.iter().take(3) {
        let prefix = ctx.prefix;
        writeln!(
            out,
            "      do {{ /* numeric factory */
        if (_wrapped || vm->gc_stress || budget<=3u || vm->fuel_remaining_u64!=UINT64_MAX ||
            vm->aot_depth>=61u || vm->frames_end-fp<=3 ||
            (size_t)(vm->reg_stack_end-(fp->regs+fp->num_regs))<72u) break;"
        )
        .ok()?;
        guard_closure(&mut out, "_cp_cv", prefix, id);
        writeln!(out,"        if ({prefix}_factory_{id}(vm,cage,r{a},r{b},&r{dst})) {{ budget-=3u; _wrapped=1; }}
      }} while (0);").ok()?;
    }
    (!out.is_empty()).then_some(out)
}

// A no-argument method can reduce the virtual fields to a number, then
// construct its result from the same fields. Neither call can publish this.
fn transform(ctx: &EmitCtx<'_>, idx: usize, tmp: u8, out: &mut String, n: u8) -> Option<()> {
    let caller = ctx.fa;
    let next = caller.insts.get(idx + 1)?;
    let CallProp0 { obj, dst, atom, ic } = next.op else {
        return None;
    };
    if obj != tmp
        || (dst != tmp && caller.live_after[idx + 1].contains(tmp))
        || caller.label_pcs.contains(&next.pc)
    {
        return None;
    }
    let lookup = |key: u16| {
        ctx.hints
            .analyses
            .iter()
            .flatten()
            .find(|f| f.meta.name_str == u32::from(key) && simple(f, 0))
    };
    let outer = lookup(atom)?;
    let [load, call, ops @ .., ctor, ret] = &outer.insts[..] else {
        return None;
    };
    let LoadThis(this) = load.op else { return None };
    let CallProp0 {
        obj,
        dst: number,
        atom: key,
        ic: inner_ic,
    } = call.op
    else {
        return None;
    };
    let Construct {
        dst: result,
        base,
        argc: argc @ 2..=4,
    } = ctor.op
    else {
        return None;
    };
    if obj != this
        || number == this
        || !matches!(ret.op,Ret(r) if r==result)
        || base + 2 + argc > 24
        || (base..base + 2 + argc).contains(&this)
    {
        return None;
    }
    let inner = lookup(key)?;
    let [first, reduce @ .., end] = &inner.insts[..] else {
        return None;
    };
    let LoadThis(receiver) = first.op else {
        return None;
    };
    let Ret(r) = end.op else { return None };
    if receiver == r {
        return None;
    }
    let prefix = ctx.prefix;
    writeln!(
        out,
        "        uint32_t holder; uint64_t method,scalar;
        if (!aot_loop_method(vm,cage,&ics[{ic}],(uint32_t)shape,&method,&holder)) break;"
    )
    .ok()?;
    guard_closure(out, "method", prefix, outer.fn_id);
    writeln!(out,"        const Pic4 *outer=vm->funcs[{}].ics;
        if (!outer || !aot_loop_method(vm,cage,&outer[{inner_ic}],(uint32_t)shape,&method,&holder)) break;",outer.fn_id).ok()?;
    guard_closure(out, "method", prefix, inner.fn_id);
    for (f, code, recv, is_inner) in [(inner, reduce, receiver, true), (outer, ops, this, false)] {
        writeln!(
            out,
            "        {{ const Pic4 *q=vm->funcs[{}].ics;
          if (!q) break;
          uint64_t v[24]; for (unsigned j=0;j<24;++j) v[j]=ETAG_UNDEFINED;",
            f.fn_id
        )
        .ok()?;
        if !is_inner {
            writeln!(out, "          v[{number}]=scalar;").ok()?;
        }
        for op in code {
            if crate::analyze::op_use_def(op.op, f.meta.num_regs)
                .1
                .contains(recv)
            {
                return None;
            }
            match op.op {
                LoadUndef(d)=>writeln!(out,"          v[{d}]=ETAG_UNDEFINED;"),
                GetGlobalById{dst:d,ic,..}=>writeln!(out,"          if (!aot_scalar_object(cage,PTAG_OBJECT|vm->global_obj,&q[{ic}],&v[{d}])) break;"),
                GetById{dst:d,obj,atom,..} if obj==recv=>writeln!(out,"          {{ uint32_t slot=aot_record_slot(shape,{atom}u);
            if (slot>={n}u) break;
            v[{d}]=f64_to_u64(fields[slot]); }}"),
                GetById{dst:d,obj,ic,..}=>writeln!(out,"          if (!aot_scalar_object(cage,v[{obj}],&q[{ic}],&v[{d}])) break;"),
                Add{dst:d,a,b}|Sub{dst:d,a,b}|Mul{dst:d,a,b}|Div{dst:d,a,b}=>{
                    let sign=match op.op {Add{..}=>"+",Sub{..}=>"-",Mul{..}=>"*",_=>"/"};
                    writeln!(out,"          if (v[{a}]>=FIRST_TAG_BITS || v[{b}]>=FIRST_TAG_BITS) break;
          v[{d}]=f64_to_u64(u64_to_f64(v[{a}]) {sign} u64_to_f64(v[{b}]));")
                }
                CallThis1{dst:d,callee:c,a0:a,..}=>writeln!(out,"          if ((v[{c}]&PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)v[{c}]]!=CELL_NATIVE_FN ||
              rd_u32(cage+(uint32_t)v[{c}]+4)!=BID_MATH_SQRT || v[{a}]>=FIRST_TAG_BITS) break;
          v[{d}]=f64_to_u64(sqrt(u64_to_f64(v[{a}])));"),
                _=>return None,
            }.ok()?;
        }
        if is_inner {
            writeln!(
                out,
                "          scalar=v[{r}]; if (scalar>=FIRST_TAG_BITS) break; }}"
            )
            .ok()?;
        } else {
            writeln!(out,"          uint32_t saved=vm->nursery_ptr; uint64_t obj;
          if ({prefix}_forward(vm,cage,v[{base}],v+{base}+2,{argc},2,&obj)!=2) {{vm->nursery_ptr=saved; break;}}
          r{dst}=obj; }}").ok()?;
        }
    }
    for j in 0..ctx.cse.num_slots {
        writeln!(out, "        _cse_hdr_{j}=0;").ok()?;
    }
    writeln!(
        out,
        "        budget-=7u; goto scalar_done_{idx};
    }} while (0);"
    )
    .ok()?;
    Some(())
}

// The cached chain may contain the constructor's own prototype property.
// All values are private until the last guard succeeds.
fn factory_path(ctx: &EmitCtx<'_>, idx: usize) -> Option<(String, usize)> {
    let fa = ctx.fa;
    let GetGlobalById { dst, ic, .. } = fa.insts[idx].op else {
        return None;
    };
    let mut regs = vec![dst];
    for op in fa.insts[idx + 1..].iter().take(5) {
        let GetById {
            dst, obj, ic: slot, ..
        } = op.op
        else {
            break;
        };
        if Some(&obj) != regs.last()
            || usize::from(slot) != usize::from(ic) + regs.len()
            || fa.label_pcs.contains(&op.pc)
        {
            break;
        }
        regs.push(dst);
    }
    let n = regs.len();
    if n < 3 {
        return None;
    }
    let prefix = ctx.prefix;
    let mut out = format!(
        "    {{ /* numeric factory path */
        uint64_t values[{n}]; if ({prefix}_factory_path(vm,cage,&ics[{ic}],{n},values)) {{
"
    );
    // live_after omits the instruction's own definition. Commit the last
    // value of each destination, including the final method register.
    for (i, r) in regs.iter().enumerate() {
        if !regs[i + 1..].contains(r) {
            writeln!(out, "            r{r}=values[{i}];").ok()?;
        }
    }
    for j in 0..ctx.cse.num_slots {
        writeln!(out, "            _cse_hdr_{j}=0;").ok()?;
    }
    writeln!(
        out,
        "            goto scalar_done_{idx};
        }}
    }}"
    )
    .ok()?;
    Some((out, n - 1))
}

fn guard_factory(out: &mut String, ctx: &EmitCtx<'_>, idx: usize, id: u32) -> Option<()> {
    match ctx.fa.insts[idx].op {
        CallThis2 { callee, .. } => guard_closure(out, &format!("r{callee}"), ctx.prefix, id),
        CallProp2 { obj, ic, .. } => {
            writeln!(out,"        uint64_t callee; if (!aot_scalar_object(cage,r{obj},&ics[{ic}],&callee)) break;").ok()?;
            guard_closure(out, "callee", ctx.prefix, id);
        }
        _ => unreachable!(),
    }
    Some(())
}

// Two adjacent factories may pass the first result entirely as doubles.
// Only property loads can consume it. A failed second allocation is private
// and rolls back before the ordinary first call executes.
fn chain(ctx: &EmitCtx<'_>, idx: usize, tmp: u8, a0: u8, a1: u8) -> Option<(String, usize)> {
    let fa = ctx.fa;
    let next = &fa.insts[idx + 1];
    let CallThis2 {
        dst,
        callee: second,
        this_r,
        a0: x,
        a1: y,
    } = next.op
    else {
        return None;
    };
    if (tmp == x) == (tmp == y)
        || [second, this_r].contains(&tmp)
        || (dst != tmp && fa.live_after[idx + 1].contains(tmp))
        || fa.label_pcs.contains(&next.pc)
    {
        return None;
    }
    let arg = u8::from(tmp == y);
    let real = if arg == 0 { y } else { x };
    if let Some(result) = triple(ctx, idx, arg, real, tmp) {
        return Some(result);
    }
    let lookup = |site| {
        ctx.hints
            .factories
            .get(&u32::from(method_atom_within(fa, site, 24)?))
    };
    let mut out = String::new();
    let prefix = ctx.prefix;
    for &id in lookup(idx)?.iter().take(3) {
        let Some((_, count)) = producer(ctx.hints.analyses[id as usize].as_ref()?, false) else {
            continue;
        };
        for &other in lookup(idx + 1)?.iter().take(3) {
            let Some((_, _)) = factory(
                ctx.hints.analyses[other as usize].as_ref()?,
                true,
                Some(arg),
            ) else {
                continue;
            };
            out.push_str("    do { /* scalar factory argument */\n");
            guard_factory(&mut out, ctx, idx, id)?;
            guard_closure(&mut out, &format!("r{second}"), prefix, other);
            writeln!(
                out,
                "        if (vm->gc_stress || budget<=6u || vm->fuel_remaining_u64!=UINT64_MAX ||
            vm->aot_depth>=61u || vm->frames_end-fp<=3 ||
            (size_t)(vm->reg_stack_end-(fp->regs+fp->num_regs))<72u) break;
        double fields[4]; uint64_t shape;
        if (!{prefix}_produce_{id}(vm,cage,r{a0},r{a1},fields,&shape)) break;"
            )
            .ok()?;

            writeln!(out,"        if (!{prefix}_consume_{other}_{arg}(vm,cage,r{real},fields,shape,{count},&r{dst})) break;").ok()?;
            for j in 0..ctx.cse.num_slots {
                writeln!(out, "        _cse_hdr_{j}=0;").ok()?;
            }
            writeln!(
                out,
                "        budget-=6u; goto scalar_done_{idx};
    }} while(0);"
            )
            .ok()?;
        }
    }
    (!out.is_empty()).then_some((out, 1))
}

// Keep the middle result virtual too if it goes straight into another
// guarded call. Its output buffer cannot alias its input because a later
// field expression may still need the old values.
fn triple(ctx: &EmitCtx<'_>, idx: usize, arg: u8, real: u8, tmp: u8) -> Option<(String, usize)> {
    let fa = ctx.fa;
    let CallThis2 {
        dst: middle,
        callee: second,
        ..
    } = fa.insts[idx + 1].op
    else {
        return None;
    };
    let last = fa.insts.get(idx + 2)?;
    let CallThis2 {
        dst,
        callee,
        this_r,
        a0: x,
        a1: y,
    } = last.op
    else {
        return None;
    };
    if fa.label_pcs.contains(&last.pc)
        || (middle == x) == (middle == y)
        || [callee, this_r].contains(&middle)
        || (middle != dst && fa.live_after[idx + 2].contains(middle))
        || (middle != tmp && [callee, this_r, x, y].contains(&tmp))
    {
        return None;
    }
    let (a0, a1) = match fa.insts[idx].op {
        CallThis2 { a0, a1, .. } | CallProp2 { a0, a1, .. } => (a0, a1),
        _ => return None,
    };
    let last_arg = u8::from(middle == y);
    let ext = if last_arg == 0 { y } else { x };
    let lookup = |site| {
        ctx.hints
            .factories
            .get(&u32::from(method_atom_within(fa, site, 32)?))
    };
    let mut out = String::new();
    let prefix = ctx.prefix;
    for &mid in lookup(idx + 1)?.iter().take(3) {
        let f = ctx.hints.analyses[mid as usize].as_ref()?;
        if f.meta.num_params != 2 {
            continue;
        }
        let Some((raw, width)) = factory(f, false, Some(arg)) else {
            continue;
        };
        let raw = raw.replace("SCALAR_CTOR", &format!("{prefix}_forward"));
        let mut start = String::new();
        for &id in lookup(idx)?.iter().take(3) {
            let Some((_, count)) = producer(ctx.hints.analyses[id as usize].as_ref()?, false)
            else {
                continue;
            };
            start.push_str("        do {\n");
            guard_factory(&mut start, ctx, idx, id)?;
            writeln!(start,"            if ({prefix}_produce_{id}(vm,cage,r{a0},r{a1},input_fields,&input_shape)) count={count};
        }} while(0);").ok()?;
        }
        let mut end = String::new();
        for &id in lookup(idx + 2)?.iter().take(3) {
            let f = ctx.hints.analyses[id as usize].as_ref()?;
            if factory(f, true, Some(last_arg)).is_none() {
                continue;
            }
            end.push_str("        do {\n");
            guard_closure(&mut end, &format!("r{callee}"), prefix, id);
            writeln!(end,"            if (!{prefix}_consume_{id}_{last_arg}(vm,cage,r{ext},fields,shape,{width},&r{dst})) break;").ok()?;
            for j in 0..ctx.cse.num_slots {
                writeln!(end, "            _cse_hdr_{j}=0;").ok()?;
            }
            writeln!(
                end,
                "            budget-=9u; goto scalar_done_{idx};
        }} while(0);"
            )
            .ok()?;
        }
        if start.is_empty() || end.is_empty() {
            continue;
        }
        out.push_str("    do { /* three scalar factories */\n");
        guard_closure(&mut out, &format!("r{second}"), prefix, mid);
        let other = 1 - arg;
        writeln!(
            out,
            "        if (vm->gc_stress || budget<=9u || vm->fuel_remaining_u64!=UINT64_MAX ||
            vm->aot_depth>=61u || vm->frames_end-fp<=3 ||
            (size_t)(vm->reg_stack_end-(fp->regs+fp->num_regs))<72u) break;
        double input_fields[4],fields[4]; uint64_t input_shape; uint32_t count=0;
        const Pic4 *p=vm->funcs[{mid}].ics;
        if(!p) break;
{start}
        if(!count) break;
        uint64_t t[24]; for(unsigned j=0;j<24;++j) t[j]=ETAG_UNDEFINED;
        t[{other}]=r{real}; t[{arg}]=ETAG_TRUE;
{raw}
{end}
    }} while(0);"
        )
        .ok()?;
    }
    (!out.is_empty()).then_some((out, 2))
}

#[cfg(test)]
mod tests {
    #[test]
    fn virtual_fields_follow_the_live_initializer() {
        let src = r#"
            function make(){return function(){this.init.apply(this,arguments);};}
            var Root={N:{Vec:make()}}, calls=0;
            Root.N.Vec.prototype={
                init:function(x,y){this.x=x?x:0;this.y=y?y:0;},
                mix:function(a,b){return new Root.N.Vec(a.x-b.x,a.y-b.y);},
                combine:function(v){return this.x*v.x+this.y*v.y;}
            };
            function pair(u,w){
                var z=Root.N.Vec.prototype.mix(u.a,w.a);
                var q=z.combine(u.dir);
                var t=z.combine(z);
                return q+t;
            }
            function counted(u,w,n) {
                var sum=0;
                for(var i=0;i<n;++i) {
                    u.a.x=(i&31)*0.125;
                    var z=Root.N.Vec.prototype.mix(u.a,w.a);
                    var q=z.combine(u.dir);
                    var t=z.combine(z);
                    sum+=q+t;
                }
                return sum;
            }
            var p={a:new Root.N.Vec(1,2),dir:new Root.N.Vec(3,4)},s={a:new Root.N.Vec(1,1)};
            print(counted(p,s,1000),p.a.x,counted(p,s,50000),p.a.x);
            p.dir=p.a;
            print(counted(p,s,500),p.a.x);
            p.dir=new Root.N.Vec(3,4);
            var original=Root.N.Vec.prototype.combine;
            Root.N.Vec.prototype.combine=function(v){calls++;return this.y+v.x;};
            print(counted(p,s,10),calls);
            Root.N.Vec.prototype.combine=original;
            calls=0;
            function exercise(){
                var a=new Root.N.Vec(2.5,5), b=new Root.N.Vec(1,2.25);
                var u={a:a,dir:b}, w={a:b}, total=0;
                for(var i=0;i<80;i++)total+=pair(u,w);
                u.dir={get x(){calls++;return 13;},y:7};
                print(total,pair(u,w),calls);
            }
            exercise();
            Root.N.Vec.prototype.init=function(x,y){this.y=x?x:0;this.x=y?y:0;};
            exercise();
            Root.N.Vec.prototype.init=function(x,y){this.z=x?x:0;this.y=y?y:0;};
            Root.N.Vec.prototype.x=10;
            exercise();
        "#;
        let ibc = ibex_compile::compile_source(
            src,
            &ibex_compile::CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let code = crate::emit_c_module(&ibc).unwrap();
        assert!(code.contains("bound numeric record region"));
        let (_, body) = code.split_once("for(;iter<stop;++iter)").unwrap();
        let body = body.split_once("uint32_t packed;").unwrap().0;
        assert!(!body.contains("ics[") && !body.contains("aot_") && !body.contains("break;"));
        if crate::find_aot_rt_lib().is_none() {
            assert!(
                std::process::Command::new("cargo")
                    .args(["build", "--release", "-p", "ibex-aot-rt"])
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let bin = std::env::temp_dir().join(format!("ibex-record-layout-{}", std::process::id()));
        crate::compile_aot_binary(
            &ibc,
            &bin,
            &crate::CompileAotOptions {
                ubsan: true,
                ..Default::default()
            },
        )
        .unwrap();
        let result = std::process::Command::new(&bin).output().unwrap();
        std::fs::remove_file(bin).unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&result.stdout).trim(),
            "9972.9375 0.875 501093.875 1.875\n4098.4375 2.375\n45.625 20\n1400 48.5625 1\n1275 48.5625 2\n17100 256.8125 3"
        );
    }

    #[test]
    fn nested_factory_arguments_keep_both_call_hints() {
        let src = r#"
            function make(){return function(){this.init.apply(this,arguments);};}
            var Root={N:{Vec:make()}};
            Root.N.Vec.prototype={
                init:function(x,y){this.x=x?x:0;this.y=y?y:0;},
                mix:function(a,b){return new Root.N.Vec(a.x-b.x,a.y-b.y);},
                scale:function(a,b){var v=new Root.N.Vec(0,0);v.x=a.x*b;v.y=a.y*b;return v;}
            };
            function f(a,b){return Root.N.Vec.prototype.mix(a,Root.N.Vec.prototype.scale(b,2));}
        "#;
        let ibc = ibex_compile::compile_source(
            src,
            &ibex_compile::CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let code = crate::emit_c_module(&ibc).unwrap();
        assert_eq!(code.matches("/* numeric factory */").count(), 2);
        assert!(code.contains("/* numeric factory path */"));
        assert!(code.contains("/* scalar factory argument */"));
    }
}
