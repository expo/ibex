//! Puts the tier together: compiles every group that can be, and lets the interpreter enter
//! them. `ty_root_<fn>` tries the compiled form of a function before its ordinary one.

use super::emit::{Body, Emit, Form, Tables, form};
use super::heap::LOCAL;
use super::plan::{Plan, Target};
use super::solve::Solver;
use super::types::UNK;
use ibex_bc::ModuleView;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

const RUNTIME: &str = include_str!("runtime.c");

/// What the generated program's `main` hands to the VM.
#[derive(Default)]
pub(crate) struct Tier {
    /// Functions with a compiled form.
    pub(crate) roots: BTreeSet<u32>,
    /// Constructor -> fields its instances need room for.
    pub(crate) caps: BTreeMap<u32, usize>,
}

pub(crate) fn emit(
    out: &mut String,
    view: &ModuleView<'_>,
    certified: Option<(u32, bool)>,
    traversals: &BTreeMap<u32, usize>,
    word_calls: &[(u32, u16, u16)],
    memoize: bool,
) -> Result<Tier, String> {
    let s = Solver::run(view)?;
    let mut p = Plan::new(s);
    let n = p.groups.len();
    // Groups that can be on the stack twice.
    let calls: Vec<BTreeSet<usize>> = p
        .groups
        .iter()
        .map(|g| g.facts.targets.iter().flatten().filter_map(|t| if let Target::Group(g) = t { Some(*g) } else { None }).collect())
        .collect();
    let recursive: BTreeSet<usize> = (0..n)
        .filter(|&g| {
            let (mut seen, mut todo) = (BTreeSet::new(), calls[g].iter().copied().collect::<Vec<_>>());
            while let Some(x) = todo.pop() {
                if seen.insert(x) {
                    todo.extend(&calls[x]);
                }
            }
            seen.contains(&g)
        })
        .collect();
    let mut bodies = vec![Body::default(); n];
    let mut tables = Tables { graph: certified.and_then(|(id, enabled)| enabled.then_some(id)), ..Tables::default() };
    let mut converged = false;
    for _ in 0..40 {
        tables.caches = 0;
        let new: Vec<Body> = (0..n).map(|g| Emit::new(&mut p, &mut tables, &bodies, &recursive, g).run()).collect();
        let same = new.iter().zip(&bodies).all(|(a, b)| {
            a.graph_call == b.graph_call && a.fails == b.fails && a.bad.is_some() == b.bad.is_some() && a.calls == b.calls && a.forwarded == b.forwarded && a.batch == b.batch
        });
        bodies = new;
        if same {
            converged = true;
            break;
        }
    }
    if !converged {
        return Ok(Tier::default());
    }
    if std::env::var_os("WH_LOG").is_some() {
        for (g, b) in bodies.iter().enumerate() {
            eprintln!("group {g} {} class {:?} fresh {} shared {}: {}", p.s.fn_name(p.groups[g].key.fn_id), p.groups[g].key.class, p.groups[g].key.fresh, b.shared, b.bad.as_deref().unwrap_or("ok"));
        }
    }
    let copies = super::copies::Copies::find(&p, &bodies, &recursive, memoize);
    if memoize {
        tables.reuse = super::reuse::Reuse::find(&p, &bodies);
    }
    tables.forward = super::forward::Forward::find(&p, &bodies);
    if tables.forward.any() || tables.reuse.any() || (0..n).any(|g| copies.takes(g)) {
        tables.copies = copies;
        tables.caches = 0;
        bodies = (0..n).map(|g| Emit::new(&mut p, &mut tables, &bodies, &recursive, g).run()).collect();
    }
    let closure = |g: usize| {
        let (mut seen, mut todo) = (BTreeSet::new(), vec![g]);
        while let Some(x) = todo.pop() {
            if seen.insert(x) {
                todo.extend(&bodies[x].callees);
            }
        }
        seen
    };
    // A dense affine loop already validates its complete ranges before the
    // first store. Keep that entry reachable through direct callers too.
    let affine: BTreeSet<_> = p.s.funcs.iter()
        .filter(|f| !crate::loop_opt::affine::plan_affine_loops(&f.fa).is_empty())
        .map(|f| f.fa.fn_id)
        .collect();
    // Entries: code outside the tier calls functions with a known receiver class or none.
    let mut roots: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for g in 0..n {
        let x = &p.groups[g];
        if bodies[g].bad.is_some() || x.key.fresh || x.args.len() > usize::from(p.s.funcs[x.key.fn_id as usize].fa.meta.num_params) {
            continue;
        }
        // The caller must be sure to mean this group: there is no other, or the receiver tells.
        if !alone(&p, g) && x.key.class.is_none_or(|c| ambiguous(&p, x, c)) {
            continue;
        }
        // @ref LLP 0024#33-static-whole-program-aot — a direct caller can
        // inline past a graph certificate or a scalarized traversal sentinel.
        // Packed callers also need the word kernel’s ordinary entry to
        // warm the input and output PICs used by their guards.
        let tree = closure(g);
        if tree.iter().any(|&i| {
            let id = p.groups[i].key.fn_id;
            certified.is_some_and(|(root, _)| id == root)
                || traversals.contains_key(&id)
                || affine.contains(&id)
                || word_calls.iter().any(|&(fid, _, _)| id == fid)
        }) {
            continue;
        }
        // Everything its call tree names must have its final value before the first call.
        let first = x.ctxs.iter().map(|&c| p.s.ctxs[c as usize].first.clone()).reduce(|a, b| match (a, b) { (Some(a), Some(b)) => Some(a.min(b)), _ => None }).flatten();
        let ready = tree.iter().flat_map(|&x| &bodies[x].handles).all(|o| first.as_ref().is_some_and(|f| p.ready[o][..] < f[..]));
        if std::env::var_os("WH_LOG").is_some() && !ready {
            let late: Vec<String> = closure(g).iter().flat_map(|&x| &bodies[x].handles).filter(|o| !first.as_ref().is_some_and(|f| p.ready[o][..] < f[..])).map(|&o| format!("{} {:?}", p.s.obj_name(o), p.ready[&o])).collect();
            eprintln!("no root {g} {} first {first:?}: {late:?}", p.s.fn_name(x.key.fn_id));
        }
        if ready {
            roots.entry(x.key.fn_id).or_default().push(g);
        }
    }
    if roots.is_empty() {
        return Ok(Tier::default());
    }
    let live: BTreeSet<usize> = roots.values().flatten().flat_map(|&g| closure(g)).collect();
    let mut tier = Tier::default();
    for o in &p.s.objs {
        if let super::heap::Kind::Inst(c) = o.kind
            && let super::heap::Kind::Closure(f) = p.s.objs[c as usize].kind
            && let Some(init) = &o.init
        {
            let cap = tier.caps.entry(f).or_default();
            *cap = (*cap).max((init.len() + 1) & !1).clamp(4, 32);
        }
    }
    let caps: String = tier.caps.iter().map(|(f, c)| format!("{{{f},{c}}},")).collect();
    let _ = writeln!(out, "static const struct {{ uint32_t fn, cap; }} wh_cap[]={{{caps}}};");
    tables_c(out, &p, &mut tables);
    out.push_str(RUNTIME);
    let mut e = String::new();
    let inline = inline(&p, &bodies, &live, &recursive);
    for &g in &live {
        let sig = Emit::new(&mut p, &mut tables, &bodies, &recursive, g).signature(g);
        let how = if inline.contains(&g) { "IBEX_ALWAYS_INLINE" } else { "static __attribute__((noinline))" };
        let _ = writeln!(out, "{how} {sig};");
        let _ = writeln!(e, "{how} {}", bodies[g].code);
    }
    out.push_str(&e);
    for (id, groups) in &roots {
        root(out, &mut p, &mut tables, &bodies, &recursive, *id, groups, &|g| closure(g));
        tier.roots.insert(*id);
    }
    Ok(tier)
}

/// Groups to compile into their callers: those called from one place, and small ones.
fn inline(p: &Plan<'_>, bodies: &[Body], live: &BTreeSet<usize>, recursive: &BTreeSet<usize>) -> BTreeSet<usize> {
    const SMALL: usize = 60;
    const LARGE: usize = 1500;
    let mut sites: BTreeMap<usize, usize> = BTreeMap::new();
    for g in live {
        for (&c, &n) in &bodies[*g].calls {
            *sites.entry(c).or_default() += n;
        }
    }
    // Callees first, so that a function's size counts what is already part of it.
    let (mut out, mut size) = (BTreeSet::new(), BTreeMap::<usize, usize>::new());
    let mut todo: Vec<usize> = live.iter().copied().collect();
    while let Some(i) = todo.iter().position(|g| bodies[*g].callees.iter().all(|c| size.contains_key(c) || recursive.contains(c))) {
        let g = todo.swap_remove(i);
        let own = p.s.funcs[p.groups[g].key.fn_id as usize].fa.insts.len();
        let all = own + bodies[g].calls.iter().filter(|(c, _)| out.contains(*c)).map(|(c, n)| size[c] * n).sum::<usize>();
        size.insert(g, all);
        if !recursive.contains(&g) && (all <= SMALL || (sites.get(&g) == Some(&1) && all <= LARGE)) {
            out.insert(g);
        }
    }
    out
}

/// Every call of the function is one of group g.
fn alone(p: &Plan<'_>, g: usize) -> bool {
    let id = p.groups[g].key.fn_id;
    !p.stray.contains(&id) && p.groups.iter().filter(|x| x.key.fn_id == id).count() == 1
}

/// Whether a receiver with the prototype of class `c` can belong to another context of the
/// function. Objects made once and escaped ones share that prototype but have no class.
fn ambiguous(p: &Plan<'_>, g: &super::plan::Group, c: usize) -> bool {
    let proto = p.classes[c].proto;
    p.s.ctxs.iter().enumerate().filter(|(i, x)| x.fn_id == g.key.fn_id && !g.ctxs.contains(&(*i as u32))).any(|(_, x)| {
        let this = p.s.types.get(x.this);
        this.bits & UNK != 0
            || this.objs.iter().any(|&o| {
                let t = p.s.types.get(p.s.objs[(o & !LOCAL) as usize].proto);
                t.bits & UNK != 0 || t.objs.contains(&proto)
            })
    })
}

fn tables_c(out: &mut String, p: &Plan<'_>, t: &mut Tables) {
    // A handle needs its parent, which may not be one yet.
    let mut todo: Vec<u32> = t.handles.keys().copied().collect();
    while let Some(o) = todo.pop() {
        let up = p.paths[&o].0;
        if up != 0 && !t.handles.contains_key(&up) {
            let n = t.handles.len();
            t.handles.insert(up, n);
            todo.push(up);
        }
        if let super::plan::Step::Prop(n) = p.paths[&o].1 {
            let k = t.names.len();
            t.names.entry(n).or_insert(k);
        }
    }
    for &c in t.shapes.keys() {
        for &f in &p.classes[c].fields {
            let k = t.names.len();
            t.names.entry(f).or_insert(k);
        }
    }
    let order = |m: &BTreeMap<u32, usize>| {
        let mut v: Vec<(usize, u32)> = m.iter().map(|(k, i)| (*i, *k)).collect();
        v.sort_unstable();
        v
    };
    // C universal character names reject control bytes. Fixed-width octal also
    // prevents the next digit from becoming part of the escape.
    let names: String = order(&t.names).iter().map(|&(_, n)| {
        let name = p.s.name(n);
        let bytes: String = name.bytes().map(|b| format!("\\{b:03o}")).collect();
        format!("{{\"{bytes}\",{}u}},", name.len())
    }).collect();
    let mut lists: Vec<(usize, usize)> = t.shapes.iter().map(|(c, i)| (*i, *c)).collect();
    lists.sort_unstable();
    let (mut fields, mut starts) = (String::new(), vec![0usize]);
    for &(_, c) in &lists {
        for f in &p.classes[c].fields {
            let _ = write!(fields, "{},", t.names[f]);
        }
        // One more entry than fields: the shape before the first.
        fields.push_str("0,");
        starts.push(starts.last().unwrap() + p.classes[c].fields.len() + 1);
    }
    let shapes: BTreeMap<u32, usize> = lists.iter().map(|&(i, c)| (p.classes[c].proto, i)).collect();
    let paths: String = order(&t.handles)
        .iter()
        .map(|&(_, o)| {
            let (up, step) = &p.paths[&o];
            let (kind, arg) = match step {
                super::plan::Step::Prop(n) => (0, t.names[n]),
                super::plan::Step::Upval(i) => (1, *i),
            };
            let f = if let super::heap::Kind::Closure(f) = p.s.objs[o as usize].kind { f } else { u32::MAX };
            format!("{{{},{kind}u,{arg}u,{f}u,{}u}},", if *up == 0 { 0 } else { t.handles[up] + 1 }, shapes.get(&o).map_or(0, |i| i + 1))
        })
        .collect();
    let globals: String = order(&t.globals).iter().map(|&(_, n)| format!("{},", t.names[&n])).collect();
    let _ = writeln!(
        out,
        "
enum {{ WH_NH={}, WH_NG={}, WH_NS={}, WH_NN={} }};
static const struct {{ const char *s; uint32_t n; }} wh_names[WH_NN+1]={{{names}{{0,0}}}};
static uint32_t wh_atoms[WH_NN+1];
/* How to reach each named object: 1 + the handle it hangs on (0: the global object), what to
   read there, the function it must be, 1 + the shape list of instances it is the prototype of. */
typedef struct {{ uint32_t up, kind, arg, fn, shapes; }} WhPath;
static const WhPath wh_path[WH_NH+1]={{{paths}{{0,0,0,0,0}}}};
static const uint16_t wh_gn[WH_NG+1]={{{globals}0}}, wh_fields[]={{{fields}0}};
static const uint32_t wh_sho[]={{{}}};",
        t.handles.len(),
        t.globals.len(),
        starts.last().unwrap(),
        t.names.len(),
        starts.iter().map(|s| format!("{s},")).collect::<String>()
    );
}

/// A call tree with no mutable inputs or escaping stores can use its own
/// nursery region. Only a normal return discards it. A side exit hands all
/// allocated objects to the interpreter, including the ones live in callers.
/// @ref LLP 0024#33-static-whole-program-aot — ownership across a call tree
fn private_region(p: &Plan<'_>, bodies: &[Body], tree: &BTreeSet<usize>, g: usize) -> bool {
    use crate::analyze::DecodedOp;
    use super::types::{NUM, BOOL, NULLISH};
    let root = &p.groups[g];
    let ret = p.s.types.get(root.ret);
    root.args.is_empty() && !ret.is_obj() && ret.bits & !(NUM | BOOL | NULLISH) == 0
        && !p.s.funcs[root.key.fn_id as usize].fa.insts.iter().any(|i| matches!(i.op, DecodedOp::LoadThis(_)))
        && tree.iter().any(|&i| bodies[i].allocates)
        && tree.iter().all(|&i| !bodies[i].shared)
}

#[allow(clippy::too_many_arguments)]
fn root(out: &mut String, p: &mut Plan<'_>, t: &mut Tables, bodies: &[Body], rec: &BTreeSet<usize>, id: u32, groups: &[usize], tree: &dyn Fn(usize) -> BTreeSet<usize>) {
    let mut arms = String::new();
    let mut decls = String::new();
    for &g in groups {
        let tree = tree(g);
        let handles: BTreeSet<usize> = tree.iter().flat_map(|&x| &bodies[x].handles).map(|o| t.handles[o]).collect();
        let globals: BTreeSet<usize> = tree.iter().flat_map(|&x| &bodies[x].globals).map(|n| t.globals[n]).collect();
        let list = |s: &BTreeSet<usize>| s.iter().map(|x| format!("{x},")).collect::<String>();
        let _ = writeln!(decls, "static const uint16_t wh_need_{g}[]={{{}0}},wh_gneed_{g}[]={{{}0}};static uint8_t wh_ok_{g};static uint32_t wh_miss_{g};", list(&handles), list(&globals));
        let x = &p.groups[g];
        let (args, ret, class) = (x.args.clone(), form(p.s.types.get(x.ret)), x.key.class);
        let test = match class.filter(|_| !alone(p, g)) {
            Some(c) => match t.handles.get(&p.classes[c].proto) {
                Some(h) => format!("(t_&7u)==0u&&WH_PROTO(t_)==WH_H({h})"),
                None => continue,
            },
            None => "1".into(),
        };
        let mut conv = String::new();
        let mut call = String::new();
        for (k, &a) in args.iter().enumerate() {
            let a = p.s.types.get(a);
            let v = format!("fp->regs[{k}]");
            let f = form(a);
            let _ = match f {
                Form::Int => write!(conv, "double e{k};if({v}>=FIRST_TAG_BITS)return INT32_MIN;e{k}=u64_to_f64({v});if(!(e{k}>=-9007199254740992.0&&e{k}<=9007199254740992.0))return INT32_MIN;int64_t a{k}=(int64_t)e{k};if((double)a{k}!=e{k}||(a{k}==0&&signbit(e{k})))return INT32_MIN;"),
                Form::Dbl => write!(conv, "if({v}>=FIRST_TAG_BITS)return INT32_MIN;double a{k}=u64_to_f64({v});"),
                Form::Bool => write!(conv, "if({v}!=ETAG_BOOL&&{v}!=(ETAG_BOOL|1u))return INT32_MIN;int a{k}={v}==(ETAG_BOOL|1u);"),
                _ => write!(conv, "uint32_t a{k};if(!pack_sv_noalloc({v},&a{k}))return INT32_MIN;"),
            };
            let _ = write!(call, ",a{k}");
        }
        let (ty, back) = match ret {
            Form::Int => ("WhI", "f64_to_u64((double)r_.v)"),
            Form::Dbl => ("WhD", "wh_dbits(r_.v)"),
            Form::Bool => ("WhS", "r_.v?ETAG_BOOL|1u:ETAG_BOOL"),
            _ => ("WhS", "unpack_sv(vm->cage_base,r_.v)"),
        };
        // Entries share one copy of the code, apart from what its callers compiled in.
        // Between recursive entries the call graph is acyclic. Reserve one
        // complete tree per segment, including the final frame that bails.
        let depth = if tree.is_disjoint(rec) { 0 } else { 8 };
        let frames = tree.len() * (depth + 1);
        let regs = tree.iter().map(|&i| p.s.funcs[p.groups[i].key.fn_id as usize].fa.meta.num_regs as usize).sum::<usize>() * (depth + 1);
        let need = bodies[g].batch.unwrap_or(0);
        let private = private_region(p, bodies, &tree, g);
        let region = u8::from(private);
        let save = if private { "uint32_t mark_=vm->nursery_ptr;" } else { "" };
        let rewind = if private { "vm->nursery_ptr=mark_;" } else { "" };
        let sig = Emit::new(p, t, bodies, rec, g).signature(g).replace(",int region", "").replace(",WhCopies *copies_", "");
        let extra = if t.copies.takes(g) { ",NULL" } else { "" };
        let params: String = (0..args.len()).map(|k| format!(",a{k}")).collect();
        let dynamic = Emit::new(p, t, bodies, rec, g).dynamic(g);
        let _ = writeln!(decls, "static __attribute__((noinline)) {} {{return wh_{g}(cage,fuel,self,{region}{}{params}{extra});}}", sig.replacen(&format!("wh_{g}("), &format!("wr_{g}("), 1), if dynamic { ",clos" } else { "" });
        let clos = if Emit::new(p, t, bodies, rec, g).dynamic(g) { ",(uint32_t)fp->closure" } else { "" };
        // @ref LLP 0024#33-static-whole-program-aot — publish local fuel before either exit
        let fail = if bodies[g].fails { format!("if(WH_RARE(r_.st)){{wh_miss_{g}++;return wh_leave(vm,fp,out_ret);}}") } else { String::new() };
        let _ = write!(
            arms,
            "
    if(wh_miss_{g}<100000u&&(wh_ok_{g}||(wh_ok_{g}=(uint8_t)wh_prepare(vm,wh_need_{g},{}u,wh_gneed_{g},{}u))||(wh_miss_{g}+=1000u,0))&&{test}){{
      if(vm->fuel_budget_left<={need}u||!wh_enter(vm,fp,{frames}u,{regs}u,{depth}u))return INT32_MIN;
#ifdef WHCOUNT
      wh_ent[{id}]++;
#endif
      {conv}{save}{ty} r_=wr_{g}(cage,vm->fuel_budget_left,t_{clos}{call});
      vm->fuel_budget_left=r_.fuel;{fail}
      *out_ret={back};{rewind}return DISPATCH_OK;
    }}",
            handles.len(),
            globals.len()
        );
    }
    let _ = writeln!(
        out,
        "{decls}#undef TY_ROOT_{id}
#define TY_ROOT_{id} 1
#define ty_root_{id} wh_root_{id}
#define ty_on_{id}() 1
static int32_t wh_root_{id}(VmState *vm, CallFrame *fp, uint64_t *out_ret) {{
    if(vm->fuel_remaining_u64!=UINT64_MAX||vm->gc_stress)return INT32_MIN;
    uint8_t *cage=vm->cage_base;uint32_t t_=SV_UNDEFINED;if(!pack_sv_noalloc(fp->this_val,&t_))return INT32_MIN;
    {arms}
    return INT32_MIN;
}}"
    );
}

// @ref LLP 0024#33-static-whole-program-aot — keep the graph certificate
// at the call site. A decline leaves the caller just before the JS call.
impl Emit<'_, '_> {
    pub(super) fn graph_call(&mut self, receiver: &str, dst: u8) -> Result<(), String> {
        self.b.shared = true;
        self.b.graph_call = true;
        self.line(format!("{{TyRet gr_=ng_call(wh_vm,wh_fp,{receiver},fuel);"));
        self.check("gr_.st");
        self.line("fuel=gr_.b;");
        self.set(dst, Form::Slot, "gr_.v");
        self.line("}");
        Ok(())
    }
}
