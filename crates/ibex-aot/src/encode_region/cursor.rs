//! @ref LLP 0037.000.000#3 — compile a forward call graph into one
//! private write set per backedge. A failed guard discards the entire
//! current iteration. The loop header is always a legal recovery point.
use super::*;
use crate::analyze::{Inst, RegSet, op_use_def};
use crate::emit::EmitCtx;
use crate::program::{CallSite, Program, flow::Flow};
use std::collections::{BTreeMap, BTreeSet};

struct Build<'a> {
    module: &'a PreparedModule<'a>,
    graph: &'a Program,
    targets: Predictions<'a>,
    name: String,
    prefix: &'a str,
    output: String,
    methods: BTreeMap<u32, bool>,
    active: BTreeSet<u32>,
    words: usize,
    regs: u32,
}

fn word_code(w: Word, n: usize, id: u32, prefix: &str) -> String {
    let Word {
        width,
        view_ic,
        advance_ic,
        limit,
        nested_ic,
        dv_ic,
        offset_ic,
        prior_ic,
        start_ic,
        len_ic,
        setter_ic,
        ..
    } = w;
    let (low, high) = match width {
        1 => ("INT8", "UINT8"),
        2 => ("INT16", "UINT16"),
        4 => ("INT32", "FLOAT32"),
        _ => ("FLOAT64", "FLOAT64"),
    };
    format!(
        r#"
    if (v0>=FIRST_TAG_BITS) MISS;
    if (!(s->seen & (UINT64_C(1)<<{n}))) {{
        uint64_t fn;
        uint8_t *o=c+(uint32_t)tv;
        uint32_t cap=rd_u32(o)>>16, shape=rd_u32(o+OFF_HDR_EXTRA);
        const Pic4 *limit=vm->funcs[{limit}u].ics;
        if (!inline_pic_get_obj(vm,c,tv,ics+{nested_ic},&fn) ||
            !ibex_encode_closure(vm,fn,{limit}u,{prefix}_fn_{limit})) MISS;
        uint8_t *pos=ibex_encode_slot(o,shape,cap,ics+{advance_ic});
        uint8_t *view=ibex_encode_slot(o,shape,cap,ics+{view_ic});
        if (!pos || !view || pos!=ibex_encode_slot(o,shape,cap,ics+{offset_ic}) ||
            pos!=ibex_encode_slot(o,shape,cap,ics+{prior_ic}) ||
            pos!=ibex_encode_slot(o,shape,cap,limit+{start_ic}) ||
            view!=ibex_encode_slot(o,shape,cap,limit+{dv_ic}) ||
            !ib4_cursor_bind(vm,s,pos,unpack_sv(c,rd_u32(view)))) MISS;
        const PicEntry *length=limit[{len_ic}].entries;
        if (length->shape_id!=vm->dataview_shape_id || (uint8_t)length->kind_epoch!=PIC_DATAVIEW_BYTE_LEN ||
            !inline_pic_get_obj(vm,c,s->view,ics+{setter_ic},&fn) ||
            (fn&PTAG_MASK)!=PTAG_OBJECT) MISS;
        uint32_t bid=rd_u32(c+(uint32_t)fn+OFF_HDR_EXTRA);
        if (bid<BID_DATAVIEW_SET_{low} || bid>BID_DATAVIEW_SET_{high} ||
            !ibex_encode_builtin(c,fn,bid)) MISS;
        s->setters[{n}]=bid;
        s->seen |= UINT64_C(1)<<{n};
    }}
    if (!ib4_cursor_room(s,{width}u)) MISS;
    ib4_cursor_store(s->buf+s->pending,s->setters[{n}],v0);
    s->pending+={width}u;
    ++s->cost; /* capacity call in {id} */
    return 1;
"#
    )
}

impl Build<'_> {
    fn method(&mut self, id: u32) -> bool {
        if let Some(v) = self.methods.get(&id) {
            return *v;
        }
        if self.active.len() >= 5 || self.methods.len() >= 20 || !self.active.insert(id) {
            return false;
        }
        let res = self.compile(id);
        self.active.remove(&id);
        let success = res.is_some();
        if let Some(code) = res {
            self.output.push_str(&code);
        }
        self.methods.insert(id, success);
        success
    }

    fn compile(&mut self, id: u32) -> Option<String> {
        let m = self.module;
        m.compiled_fns.contains(&id).then_some(())?;
        let fa = m.analyses.get(id as usize)?.as_ref()?;
        let arity = fa.meta.num_params;
        Path::new(fa, arity)?;
        fa.live_in
            .first()?
            .iter()
            .all(|r| u16::from(r) < arity)
            .then_some(())?;
        (arity <= 2 && fa.meta.num_regs <= 40 && fa.insts.len() <= 100).then_some(())?;
        let flow = Flow::new(self.graph, id)?;
        flow.verify().then_some(())?;
        let name = self.name.clone();
        self.regs += u32::from(fa.meta.num_regs);
        if let Some(text) = plan(m, fa, self.prefix, self.targets, Some(&name)) {
            return Some(text);
        }
        let code = if let Some(w) = Path::new(fa, 1).and_then(|p| word(m, self.targets, p, None)) {
            (self.words < 16).then_some(())?;
            self.words += 1;
            self.regs += w.regs;
            word_code(w, self.words - 1, id, self.prefix)
        } else {
            let mut body = String::new();
            let mut reaches = false;
            for i in &fa.insts {
                let pc = i.pc;
                let step = self
                    .op(i, fa, &mut reaches, None)
                    .unwrap_or_else(|| "MISS;".into());
                writeln!(body, " at_{pc}: ; {step}").ok()?;
            }
            reaches.then_some(())?;
            body.push_str("    MISS;\n");
            body
        };
        let mut regs = String::new();
        for r in 0..fa.meta.num_regs {
            let init = if r < arity {
                format!("a{r}")
            } else {
                "ETAG_UNDEFINED".into()
            };
            writeln!(regs, "    uint64_t v{r}={init};").ok()?;
        }
        Some(format!(
            r#"
static inline int {name}_{id}(VmState *vm, Ib4Cursor *s, uint64_t closure, uint64_t a0, uint64_t a1) {{
    uint8_t *c=vm->cage_base;
    uint64_t tv=s->self, tmp;
    const Pic4 *ics=vm->funcs[{id}u].ics;
    {regs}
    {code}
}}
"#
        ))
    }

    fn op(
        &mut self,
        inst: &Inst,
        fa: &FuncAnalysis,
        reaches: &mut bool,
        root: Option<usize>,
    ) -> Option<String> {
        if let Some(site) = CallSite::at(inst) {
            let recv = site.receiver?;
            let dst = site.dst;
            let id = self.targets.single(fa, inst);
            if let Some(id) = id.filter(|&k| self.method(k)) {
                let f = self.module.analyses.get(id as usize)?.as_ref()?;
                (site.args.len() == usize::from(f.meta.num_params)).then_some(())?;
                *reaches = true;
                let load = if let Some((_, ic)) = site.lookup {
                    format!("if (!inline_pic_get_obj(vm,c,tv,ics+{ic},&fn)) MISS;")
                } else {
                    format!("fn=v{};", site.target?)
                };
                let arg = |i| {
                    site.args
                        .get(i)
                        .map(|r| format!("v{r}"))
                        .unwrap_or_else(|| "ETAG_UNDEFINED".into())
                };
                let (a, b) = (arg(0), arg(1));
                let (prefix, name) = (self.prefix, &self.name);
                return Some(format!(
                    r#"{{
        if (v{recv}!=tv) MISS;
        uint64_t fn;
        {load}
        if (!ibex_encode_closure(vm,fn,{id}u,{prefix}_fn_{id})) MISS;
        if (++s->cost>65535u) MISS;
        if (!{name}_{id}(vm,s,fn,{a},{b})) MISS;
        v{dst}=ETAG_UNDEFINED;
    }}"#
                ));
            }
            let (atom, ic) = site.lookup?;
            fa.insts
                .iter()
                .any(|i| matches!(i.op,GetGlobalById{dst,..} if dst==recv))
                .then_some(())?;
            let [arg] = *site.args else { return None };
            return Some(format!(
                "if (!ib4_cursor_integer(vm,v{recv},{atom},ics+{ic},v{arg},&tmp)) MISS; v{dst}=tmp;"
            ));
        }
        match inst.op {
            RetUndef if root.is_none() => return Some("return 1;".into()),
            GetById { dst, obj, ic, .. } => {
                return Some(format!(
                    "if (!ib4_cursor_read(vm,s,v{obj},ics+{ic},&tmp)) MISS; v{dst}=tmp;"
                ));
            }
            GetByVal { obj, .. } | GetLength { obj, .. } if root.is_some() => {
                let op = crate::paths::ops::emit(&self.module.view, inst)?;
                return Some(format!(
                    "if (s->pending || (v{obj}&PTAG_MASK)!=PTAG_OBJECT || (c[(uint32_t)v{obj}]!=CELL_ARRAY && c[(uint32_t)v{obj}]!=CELL_OBJECT)) MISS; {op}"
                ));
            }
            LoadThis(_) => (),
            LoadZero(_)
            | LoadI8 { .. }
            | LoadI32 { .. }
            | LoadConstF64 { .. }
            | LoadTrue(_)
            | LoadFalse(_)
            | LoadUndef(_)
            | LoadNull(_)
            | Mov { .. }
            | GetGlobalById { .. }
            | Add { .. }
            | AddN { .. }
            | AddI8N { .. }
            | BitOr { .. }
            | Gt { .. }
            | Ge { .. }
            | Le { .. }
            | Lt { .. }
            | StrictEq { .. }
            | StrictNeq { .. } => (),
            op if op.jump_target().is_some() => {
                let t = op.jump_target()?;
                (t > inst.pc).then_some(())?;
                let code = crate::paths::ops::emit(&self.module.view, inst)?;
                if root.is_some_and(|e| t > e) {
                    return Some(code.replace(&format!("goto at_{t};"), "MISS;"));
                }
                return Some(code);
            }
            _ => return None,
        }
        crate::paths::ops::emit(&self.module.view, inst)
    }
}

fn region(m: &PreparedModule<'_>, ctx: &EmitCtx<'_>, top: usize) -> Option<(String, String)> {
    let f = ctx.fa;
    let graph = &m.paths.as_ref()?.graph;
    let targets = predictions(m, ctx.feedback)?;
    if f.start != Start::Entry
        || !f.needs_budget
        || f.meta.num_regs > 48
        || !ctx.lazy.is_empty()
        || !ctx.cell_cache.cached_cells.is_empty()
        || !crate::emit::loop_fast::distinct_sites(f)
        || ctx.feedback.is_some_and(|p| p.module_hash != graph.digest)
    {
        return None;
    }
    let start = f.insts.get(top)?.pc;
    let GetLength { dst, .. } = f.insts[top].op else {
        return None;
    };
    let JLeN { a, b: index, .. } = f.insts.get(top + 1)?.op else {
        return None;
    };
    (dst == a).then_some(())?;
    let steps = &f.insts[top..];
    let last = steps
        .iter()
        .take(45)
        .position(|i| i.op.jump_target() == Some(start))?;
    let latch = &steps[last];
    let guard = match latch.op {
        JTrue { cond, .. } => format!("inline_truthy(vm,c,v{cond})"),
        Jmp { .. } | Jmp32 { .. } => "1".into(),
        _ => return None,
    };
    let body = &steps[..last];
    let receiver = body.iter().find_map(CallSite::at)?.receiver?;
    let mut defs = RegSet::EMPTY;
    let mut step = 0;
    for i in body {
        let writes = op_use_def(i.op, f.meta.num_regs).1;
        if writes.contains(index) {
            if !matches!(i.op,AddI8N{dst,src,imm:1} if dst==index && src==index) {
                return None;
            }
            step += 1;
        }
        defs.union_with(writes);
    }
    let live = f.live_in[top];
    let this = if body.iter().any(|i| matches!(i.op, LoadThis(_))) {
        "fp->this_val".to_string()
    } else {
        (!defs.contains(receiver) && live.contains(receiver)).then_some(())?;
        format!("v{receiver}")
    };
    (step == 1 && live.contains(index) && defs.intersect(live).iter().all(|r| r == index))
        .then_some(())?;
    let name = format!("{}_cursor_{}_{}", ctx.prefix, f.fn_id, start);
    let mut build = Build {
        module: m,
        graph,
        targets,
        name: name.clone(),
        prefix: ctx.prefix,
        output: String::new(),
        methods: BTreeMap::new(),
        active: BTreeSet::new(),
        words: 0,
        regs: 0,
    };
    let mut reaches = false;
    let mut code = String::new();
    for inst in body {
        let op = build.op(inst, f, &mut reaches, Some(latch.pc))?;
        writeln!(code, "at_{}: ; {op}", inst.pc).ok()?;
    }
    reaches.then_some(())?;
    let mut params = String::new();
    let mut args = String::new();
    let mut regs = String::new();
    for r in 0..f.meta.num_regs as u8 {
        if r == index {
            continue;
        }
        if live.contains(r) {
            write!(params, ", uint64_t v{r}").ok()?;
            write!(args, ", r{r}").ok()?;
        } else {
            writeln!(regs, "        uint64_t v{r}=ETAG_UNDEFINED;").ok()?;
        }
    }
    let id = f.fn_id;
    let mut helpers = String::new();
    helpers.push_str(include_str!("../paths.c"));
    helpers.push_str(include_str!("checks.c"));
    helpers.push_str(include_str!("cursor.c"));
    let stack = build.regs;
    let methods = build.output;
    writeln!(
        helpers,
        r#"
#define MISS do {{ return 0; }} while(0)
{methods}
#undef MISS
#define MISS do {{ return budget; }} while(0)
static __attribute__((noinline)) uint64_t {name}(VmState *vm,CallFrame *fp,uint64_t budget,
        uint64_t *index{params}) {{
    uint8_t *c=vm->cage_base;
    const Pic4 *ics=vm->funcs[{id}u].ics;
    uint64_t tv={this};
    if (vm->gc_stress || (tv&PTAG_MASK)!=PTAG_OBJECT || (uint32_t)tv==vm->global_obj ||
        vm->frames_end-fp<=32 || vm->aot_depth+32>IBEX_AOT_MAX_DEPTH ||
        vm->reg_stack_end-(fp->regs+fp->num_regs)<{stack}u) MISS;
    uint8_t *o=c+(uint32_t)tv;
    if ((rd_u32(o)&(255u|FLAG_FROZEN|FLAG_IMMUTABLE_PROTO|FLAG_NON_EXTENSIBLE))!=CELL_OBJECT ||
        !rd_u32(o+OFF_HDR_EXTRA)) MISS;
    Ib4Cursor cursor, *s=&cursor;
    s->self=tv; s->text=0; s->seen=0; s->pos=NULL;
    s->extra=(uint32_t)(vm->reg_stack_end-(fp->regs+fp->num_regs))-{stack}u;
    for (;;) {{
        uint64_t v{index}=*index,tmp;
        s->pending=0; s->cost=1; /* taken backedge */
        {regs}
        {code}
        at_{end}: ;
        if (!({guard}) || !s->pending || budget<=s->cost) MISS;
        memcpy(s->data+s->index,s->buf,s->pending);
        s->index+=s->pending;
        uint32_t packed=(s->index<<3)|STAG_SMI;
        memcpy(s->pos,&packed,4);
        *index=v{index};
        budget-=s->cost;
    }}
}}
#undef MISS
"#,
        end = latch.pc
    )
    .ok()?;
    let call = format!(
        "    {{ uint64_t index=r{index}; budget={name}(vm,fp,budget,&index{args}); r{index}=index; }}\n"
    );
    Some((helpers, call))
}

pub(crate) fn emit(
    out: &mut String,
    helpers: &mut String,
    m: &PreparedModule<'_>,
    ctx: &EmitCtx<'_>,
    i: usize,
) {
    let expect = if ctx.feedback.is_some() {
        "window"
    } else {
        "static"
    };
    if std::env::var("IBEX_AOT_IBEX4_CURSOR").as_deref() != Ok(expect) {
        return;
    }
    if let Some((code, call)) = region(m, ctx, i) {
        helpers.push_str(&code);
        out.push_str(&call);
        ctx.reset_after_region(out);
    }
}
