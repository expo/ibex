//! C emission for the typed tier (`typed.rs` builds the `Plan` and per-function `Body`s).
//!
//! @ref LLP 0024#11-typed-tier-2026-12-12 — typed bodies, entry validation and deopt

use crate::analyze::{DecodedOp::*, FuncAnalysis, Start, analyze_function};
use crate::closed_world::{self, Class, Types, name};
use crate::typed::{Body, Plan};
use crate::typed_cert::{CertPlan, FieldSpec, emit_certifier, infer_cert};
use crate::typed_num::{Sites, args_of, define, entry, loop_back, proto};
use ibex_bc::ModuleView;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[derive(Clone)]
pub(crate) struct VarargInfo {
    pub(crate) start_pos: usize,
    pub(crate) is_args: bool,
    pub(crate) va_regs: BTreeSet<u8>,
}

pub(crate) const NULL_BIT: u32 = 1u32 << 30;
pub(crate) const UNDEF_BIT: u32 = 1u32 << 31;
pub(crate) const NULLISH: u32 = NULL_BIT | UNDEF_BIT;

pub(crate) fn bits(mask: u32) -> impl Iterator<Item = usize> {
    (0..32).filter(move |c| mask >> c & 1 == 1)
}

/// Single fixed-class mask (optional nullish bits) that needs no `q<reg>` header word.
pub(crate) fn single_fixed_or_null(classes: &[Class<'_>], m: u32) -> bool {
    let cls = m & !NULLISH;
    cls.count_ones() <= 1 && bits(cls).all(|c| classes[c].fields.len() == classes[c].base && classes[c].defaults.is_empty())
}

/// Per-label dataflow state carried across basic blocks in `typed::Plan::body_pass`.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct FlowState<'a> {
    pub(crate) facts: BTreeMap<u8, u32>,
    pub(crate) ents: BTreeSet<u8>,
    pub(crate) fields: BTreeMap<(u8, &'a [u8]), u8>,
    pub(crate) no_q: BTreeSet<u8>,
    pub(crate) smis: BTreeSet<u8>,
    pub(crate) bools: BTreeSet<u8>,
    pub(crate) arrs: BTreeMap<u8, Option<usize>>,
    pub(crate) root_arr: BTreeMap<u8, usize>,
}

pub(crate) type Flow<'a> = BTreeMap<usize, FlowState<'a>>;

/// Meet the state on one more edge into `pc`.
pub(crate) fn meet<'a>(outs: &mut Flow<'a>, pc: usize, st: &FlowState<'a>, allow_mask_no_q: bool) {
    match outs.get_mut(&pc) {
        None => drop(outs.insert(pc, st.clone())),
        Some(dst) => {
            dst.facts.retain(|r, m| {
                let Some(&x) = st.facts.get(r) else { return false };
                let u = *m | x;
                let n = dst.no_q.contains(r) || st.no_q.contains(r);
                if (u & !NULLISH).count_ones() > 1 && ((u & NULLISH) != 0 || (!allow_mask_no_q && n)) {
                    return false;
                }
                *m = u;
                if n {
                    dst.no_q.insert(*r);
                }
                true
            });
            dst.no_q.retain(|r| dst.facts.contains_key(r));
            dst.ents.retain(|r| st.ents.contains(r));
            dst.fields.retain(|k, v| st.fields.get(k) == Some(v));
            dst.smis.retain(|r| st.smis.contains(r));
            dst.bools.retain(|r| st.bools.contains(r));
            dst.arrs.retain(|r, v| st.arrs.get(r) == Some(v));
            dst.root_arr.retain(|r, v| st.root_arr.get(r) == Some(v));
        }
    }
}

const RUNTIME: &str = include_str!("typed_runtime.c");

#[derive(Default)]
pub(crate) struct Graph {
    /// Functions whose ordinary code calls `ty_root_<fn>` first.
    pub(crate) roots: BTreeMap<u32, bool>,
    /// What ordinary code needs to see.
    pub(crate) decls: String,
    /// Everything else. A build with several C files compiles it once.
    pub(crate) code: String,
}

#[allow(clippy::too_many_arguments)]
fn emit(
    prefix: &str,
    copies: &BTreeMap<u32, (String, usize)>,
    view: &ModuleView<'_>,
    all: &[Option<FuncAnalysis>],
    plan: &Plan<'_, '_>,
    bodies: &BTreeMap<u32, Body>,
    roots: Vec<u32>,
    live: BTreeSet<u32>,
    cert: Option<(&CertPlan, &BTreeMap<u32, Body>)>,
    sites: &Sites,
) -> Graph {
    let mut graph = Graph { roots: roots.iter().map(|&id| {
        let b = &bodies[&id];
        (id, !plan.owner.contains_key(&id) && b.num.is_none() && (b.has_dyn || b.callees.contains(&id)))
    }).collect(), decls: include_str!("typed_entry.h").to_owned(),
        // Bodies declare every register and argument, used or not.
        code: "#pragma GCC diagnostic push\n#pragma GCC diagnostic ignored \"-Wunused\"\n#pragma GCC diagnostic ignored \"-Wunused-parameter\"\n".to_owned() };
    let out = &mut graph.code;
    let any_dyn_root = |start: u32| -> bool {
        let (mut seen, mut todo) = (BTreeSet::new(), vec![start]);
        while let Some(f) = todo.pop() {
            if !seen.insert(f) {
                continue;
            }
            if bodies[&f].has_dyn {
                return true;
            }
            todo.extend(&bodies[&f].callees);
        }
        false
    };
    let any_dyn = live.iter().any(|f| bodies[f].has_dyn);
    let dyn_targets: Vec<u32> = live.iter().copied().filter(|id| !plan.owner.contains_key(id) && bodies[id].num.is_none()).collect();
    if roots.is_empty() {
        return Graph::default();
    }
    let used = live.iter().fold(0, |m, id| m | bodies[id].classes | bodies[id].news);
    let news = live.iter().fold(0, |m, id| m | bodies[id].news);
    let maths: BTreeSet<(u16, &str)> = live.iter().filter_map(|id| bodies[id].num.as_ref()).flat_map(|n| n.maths.iter().copied()).collect();
    let math = plan.gidx.iter().find(|(sid, _)| name(view, u32::from(**sid)) == Some(b"Math")).map(|x| *x.1);
    let Some(math) = math.or(maths.is_empty().then_some(0)) else { return Graph::default() };
    let inherits: BTreeSet<(usize, usize, u16)> = live.iter().filter_map(|id| bodies[id].num.as_ref()).flat_map(|n| n.inherits.iter().copied()).collect();
    let nf = plan.classes.iter().map(|c| c.fields.len()).max().unwrap_or(0).max(1);
    let fixed = (0..plan.classes.len()).filter(|&c| plan.fixed(c)).fold(0u32, |m, c| m | 1 << c);
    let mut defaults = Vec::new();
    let mut extras = Vec::new();
    for (c, class) in plan.classes.iter().enumerate().filter(|(c, _)| used >> c & 1 == 1) {
        for (k, f) in class.fields.iter().enumerate() {
            extras.push(format!("{{{c},{}}}", f.1));
            if k >= class.base && class.defaults.contains(f.0) {
                defaults.push(format!("{{{c},{k},{}}}", f.1));
            }
        }
    }
    let globals: BTreeSet<u16> = live.iter().flat_map(|id| bodies[id].globals.iter().copied()).collect();
    let mut gtab: Vec<(u16, u32, u8)> = vec![(0, 0, 255); plan.gidx.len()];
    for (&sid, &k) in &plan.gidx {
        let n = name(view, u32::from(sid));
        gtab[k - plan.classes.len()] = match (globals.contains(&sid), n.and_then(|g| plan.consts.get(g)), n.and_then(|g| plan.gfuns.get(g))) {
            (false, ..) => (sid, 0, 255),
            (true, Some(&v), _) => (sid, v, 1),
            (true, None, Some(&f)) if plan.plain.contains(&f) => (sid, f, 2),
            _ => (sid, 0, 3),
        };
    }
    let nc = plan.classes.len();
    let list_or = |items: Vec<String>, fallback: &str| {
        if items.is_empty() { fallback.to_owned() } else { items.join(",") }
    };
    let inits: BTreeSet<u32> = live.iter().filter_map(|id| bodies[id].num.as_ref()).flat_map(|n| n.inits.iter().copied()).collect();
    let methods: Vec<(usize, u16, u32)> = plan
        .classes
        .iter()
        .enumerate()
        .flat_map(|(c, class)| class.methods.values().filter(|m| live.contains(&m.1) || inits.contains(&m.1)).map(move |m| (c, m.0, m.1)))
        .collect();
    // Words checked per class: its prototype and instance shape, the forwarding call in its
    // constructor, and two for each property on the path to it.
    let levels = plan.classes.iter().map(|c| c.path.len() - 1).max().unwrap_or(0);
    let cs = 7 + 2 * levels;
    // Dependency indices in the generated tables are uint16_t.
    if nc * (cs + 1) + gtab.len() + methods.len() + defaults.len() + 2 * inherits.len() + maths.len() > usize::from(u16::MAX)
        || view.header.num_functions > u32::from(u16::MAX)
    {
        return Graph::default();
    }
    let observes_args = live.iter().any(|id| plan.varargs.get(id).is_some_and(|va| va.is_args) || args_of(&bodies[id]) != 0);
    let _ = writeln!(out, "#define TY_ARGS {}u", u8::from(observes_args));
    let mut offsets = vec![0];
    for class in &plan.classes {
        offsets.push(offsets.last().unwrap() + class.fields.len());
    }
    let _ = writeln!(
        out,
        "
/* @ref LLP 0024#11-typed-tier-2026-12-12 — typed bodies, entry validation and deopt */
typedef struct {{ uint32_t v, st, b, pad; }} TyRet;
enum {{ TY_PL={levels}, TY_CS={cs}, TY_NC={nc}, TY_NG={ng}, TY_NM={nm}, TY_NF={nf}, TY_ND={nd}, TY_NX={nx}, TY_NH={nh}, TY_NMF={nmf} }};
/* Kind of each global after the class ones: 1 constant, 2 function, 3 variable, 255 unused. */
static const uint8_t ty_gkind[TY_NG+1]={{{gkind}}};
#define TY_USED {used}u
#define TY_FIXED {fixed}u
#define TY_NEW {news}u
/* Globals the tier depends on: the one holding each class constructor, then those typed code
   reads or writes. A constructor stored as `G.N` is property `ty_nsid[c][0]` of global `G`, and
   so on for the `ty_plen[c]` properties of a longer path. `ty_fwd[c]` is the method that the
   constructor only forwards to, if there is one. */
static const uint16_t ty_gsid[TY_NG+1]={{{gsid}}};
static const uint16_t ty_nsid[TY_NC+1][TY_PL+1]={{{nsid}}};
static const uint8_t ty_plen[TY_NC+1]={{{plen}}};
static const uint32_t ty_fwd[TY_NC+1]={{{fwd}}};
static const uint16_t ty_psid[TY_NC+1]={{{psid}}};
static const uint8_t ty_base[TY_NC+1]={{{base}}};
/* Fields added after construction: with a prototype default, and without. */
static const struct {{ uint8_t cls, k; uint16_t sid; }} ty_dk[TY_ND+1]={{{dk}{{0,0,0}}}};
static const struct {{ uint16_t cls, sid; }} ty_xk[TY_NX+1]={{{xk}{{0,0}}}};
/* Names that class `cls` gets from the prototype of `up`. */
static const struct {{ uint16_t cls, up, sid; }} ty_inh[TY_NH+1]={{{inh}{{0,0,0}}}};
/* Every string the tier looks up by name, interned once at the first entry. */
static const uint16_t ty_atoms[]={{{atoms}0}};
static int ty_interned;
static const uint32_t ty_gval[TY_NG+1]={{{gval}}};
static const struct {{ uint16_t cls, sid; uint32_t fid; }} ty_m[TY_NM+1]={{{m}}};
static const uint16_t ty_f[]={{{f}0}};
static const uint16_t ty_fo[TY_NC+1]={{{fo}}};
/* What the running program was last seen to agree with. `ty_s[c]` is the header of a plain,
   unfrozen instance of class c whose inline capacity is exactly its field count, learned from
   the first instance met; other instances differ from it only by a larger capacity. */
#define TY_NONE UINT64_C(0xffffffff00000000)
static uint64_t ty_s[TY_NC+1], ty_gkey, ty_pkey[TY_NC+1];
static uint32_t ty_gslot[TY_NG+1], ty_mslot[TY_NM+1], ty_epoch, ty_gc_epoch;
/* Exits on a wrong guess per root, whether it runs the general functions, and the fuel its
   entries earned beyond their cost. */
typedef struct {{ uint32_t misses, general; int32_t credit; }} TyStat;
static TyStat ty_stat[{nroots}], *ty_cur = ty_stat;
/* Where each global's value lives during one typed activation: cell and byte offset. */
static uint32_t ty_gc[TY_NG+1], ty_go[TY_NG+1];
/* Witnesses: every heap word the last full check relied on and the value it had. A root's
   entry rereads only the ones its call tree depends on (`ty_dep_<fn>`). */
enum {{ TY_NW=TY_NG+TY_CS*TY_NC+TY_NM+TY_ND+2*TY_NH+2+TY_NMF, TY_MW=TY_NG+TY_CS*TY_NC+TY_NM+TY_ND+2*TY_NH }};
/* Functions of `Math`, global TY_MG, that numbers in registers are passed to. */
enum {{ {mf}TY_MG={math} }};
static const struct {{ uint32_t sid, bid; }} ty_mf[TY_NMF+1]={{{mb}{{0,0}}}};
static uint32_t ty_wa[TY_NW], ty_wv[TY_NW], ty_gobj, ty_gov, ty_prslot[TY_NC+1];
static uint64_t ty_prkey[TY_NC+1];
static int ty_ok;
static uint32_t ty_nslot[TY_NC+1][TY_PL+1], ty_dslot[TY_ND+1], ty_pd[TY_NC+1][TY_NF];
static uint64_t ty_nkey[TY_NC+1][TY_PL+1];
/* Last shape seen at each read of a property of an object of unknown class, inverted so that 0 is
   none, and the slot there. */
typedef struct {{ uint32_t nshape, slot; }} TnSite;
static TnSite tn_site[{nsites}];
/* Allocation: final constructor shape, prototype and inline capacity, per class. */
static uint32_t ty_cs[TY_NC+1], ty_cp[TY_NC+1], ty_cc[TY_NC+1], ty_xpv[TY_NC+1], ty_pv[TY_NC+1];
static uint8_t ty_xok[TY_NC+1], ty_iok[TY_NC+1];
/* Classes whose instances take several shapes: each shape met gets an entry with the slot of
   every class field (255 when absent) and the entry each added field leads to. */
#define TY_MAP 65536u
#define TY_NE 128u
static uint8_t ty_map[TY_MAP], ty_ec[TY_NE], ty_sl[TY_NE][TY_NF], ty_ad[TY_NE][TY_NF];
static uint16_t ty_en[TY_NE];
static uint32_t ty_sh[TY_NE], ty_ne = 1;
/* Typed calls stop nesting at this frame. */
static CallFrame *ty_top;
",
        ng = nc + gtab.len(),
        nroots = roots.len().max(1),
        gkind = list_or((0..nc).map(|_| "0".to_owned()).chain(gtab.iter().map(|g| g.2.to_string())).chain(["255".to_owned()]).collect(), "255"),
        nm = methods.len(),
        gsid = list_or(plan.classes.iter().map(|c| c.path[0]).chain(gtab.iter().map(|g| g.0)).chain([0]).map(|s| s.to_string()).collect(), "0"),
        psid = list_or(plan.classes.iter().map(|c| c.proto_sid).chain([0]).map(|s| s.to_string()).collect(), "0"),
        nsid = list_or(plan.classes.iter().map(|c| format!("{{{}}}", c.path[1..].iter().map(|s| format!("{s},")).collect::<String>() + "0")).map(|s| s.replace(",0}", "}")).chain(["{0}".to_owned()]).collect(), "{0}"),
        plen = list_or(plan.classes.iter().map(|c| c.path.len() - 1).chain([0]).map(|s| s.to_string()).collect(), "0"),
        fwd = list_or(plan.forwarding(all).into_iter().chain([u32::MAX]).map(|f| format!("{f}u")).collect(), "0"),
        nsites = sites.count + 1,
        base = list_or(plan.classes.iter().map(|c| c.base).chain([0]).map(|s| s.to_string()).collect(), "0"),
        atoms = plan
            .classes
            .iter()
            .flat_map(|c| c.path.iter().copied().chain([c.proto_sid]).chain(c.fields.iter().map(|f| f.1)).chain(c.methods.values().map(|m| m.0)))
            .chain(gtab.iter().map(|g| g.0))
            .chain(sites.sids.iter().copied())
            .chain(maths.iter().map(|m| m.0))
            .map(|s| format!("{s},"))
            .collect::<String>(),
        nd = defaults.len(),
        nx = extras.len(),
        nh = inherits.len(),
        nmf = maths.len(),
        mf = maths.iter().enumerate().map(|(k, m)| format!("TY_MF_{}={k},", m.0)).collect::<String>(),
        mb = maths.iter().map(|m| format!("{{{},{}}},", m.0, m.1)).collect::<String>(),
        inh = inherits.iter().map(|(c, p, sid)| format!("{{{c},{p},{sid}}},")).collect::<String>(),
        dk = defaults.iter().map(|d| format!("{d},")).collect::<String>(),
        xk = extras.iter().map(|x| format!("{x},")).collect::<String>(),
        gval = list_or(
            plan.classes
                .iter()
                .map(|c| c.ctor)
                .chain(gtab.iter().map(|g| g.1))
                .chain([0])
                .map(|v| format!("{v}u"))
                .collect(),
            "0u",
        ),
        m = list_or(methods.iter().map(|(c, sid, fid)| format!("{{{c},{sid},{fid}u}}")).chain(["{0,0,0u}".to_owned()]).collect(), "{0,0,0u}"),
        f = plan.classes.iter().flat_map(|c| c.fields.iter().map(|f| format!("{},", f.1))).collect::<String>(),
        fo = list_or(offsets.iter().map(|o| o.to_string()).collect(), "0"),
    );
    // The longest chain of calls that cannot recurse. Every pass settles at least one more level.
    let mut chain: BTreeMap<u32, usize> = BTreeMap::new();
    loop {
        let mut changed = false;
        for id in live.iter().filter(|&id| !plan.cyclic.contains(id)) {
            let n = 1 + bodies[id].callees.iter().filter_map(|c| chain.get(c)).max().copied().unwrap_or(0).max(bodies[id].num.as_ref().map_or(0, |n| n.depth));
            changed |= chain.insert(*id, n) != Some(n);
        }
        if !changed { break; }
    }
    // An entry has room for 64 frames. With more than 60 bodies, every call checks the limit.
    let _ = writeln!(out, "enum {{ TY_CHAIN={} }};\n_Static_assert(TY_CHAIN<=60,\"room for an entry\");", chain.values().max().unwrap_or(&0));
    let collect_deps = |tree: &BTreeSet<u32>| -> BTreeSet<usize> {
        let mut deps: BTreeSet<usize> = tree
            .iter()
            .flat_map(|f| bodies[f].globals.iter().map(|g| plan.gidx[g]))
            .filter(|&k| k < nc || gtab[k - nc].2 != 3)
            .collect();
        let (ng, nm) = (nc + gtab.len(), methods.len());
        let mut d = 0;
        for c in 0..nc {
            let class = &plan.classes[c];
            let n = class.fields.iter().skip(class.base).filter(|f| class.defaults.contains(f.0)).count();
            if tree.iter().any(|f| (bodies[f].classes | bodies[f].news | bodies[f].insts) >> c & 1 == 1) {
                deps.insert(c);
                let fwd = if tree.iter().any(|f| bodies[f].news >> c & 1 == 1) && class.init != class.ctor { 4..7 } else { 4..4 };
                deps.extend((0..4).chain(fwd).chain(7..7 + 2 * (class.path.len() - 1)).map(|j| ng + cs * c + j));
                deps.extend((0..n).map(|j| ng + cs * nc + nm + d + j));
            }
            if used >> c & 1 == 1 {
                d += n;
            }
        }
        let up = ng + cs * nc + nm + defaults.len();
        let at = up + 2 * inherits.len();
        let used: BTreeSet<usize> = tree.iter().filter_map(|f| bodies[f].num.as_ref()).flat_map(|n| &n.maths).filter_map(|m| maths.iter().position(|x| x == m)).collect();
        deps.extend(used.iter().flat_map(|k| [at, at + 1, at + 2 + k]));
        deps.extend(inherits.iter().enumerate().filter(|(_, h)| tree.iter().any(|f| bodies[f].num.as_ref().is_some_and(|n| n.inherits.contains(h)))).flat_map(|(k, _)| [up + 2 * k, up + 2 * k + 1]));
        deps.extend(methods.iter().enumerate().filter(|(_, m)| tree.contains(&m.2) || tree.iter().any(|f| bodies[f].num.as_ref().is_some_and(|n| n.inits.contains(&m.2)))).map(|(k, _)| ng + cs * nc + k));
        deps
    };
    if any_dyn {
        let nfns = (view.header.num_functions as usize).max(1);
        let mut dt_entries = Vec::new();
        let mut dtd: Vec<usize> = Vec::new();
        for &id in &dyn_targets {
            let fa = all[id as usize].as_ref().unwrap();
            let lim: u8 = if plan.varargs.contains_key(&id) {
                (fa.meta.num_regs.min(16) as u8).saturating_add(1)
            } else {
                255
            };
            let (mut tree, mut todo) = (BTreeSet::new(), vec![id]);
            while let Some(f) = todo.pop() {
                if tree.insert(f) {
                    todo.extend(&bodies[&f].callees);
                }
            }
            let deps = collect_deps(&tree);
            let off = dtd.len();
            dtd.extend(&deps);
            dt_entries.push(format!("{{{id}u,{lim}u,{off}u,{}u}}", deps.len()));
        }
        let dtd_str: String = dtd.iter().map(|w| format!("{w},")).collect();
        let _ = writeln!(
            out,
            "#define TY_HAS_DYN 1\nenum {{ TY_NFN = {nfns}, TY_NDT = {} }};\nstatic uint8_t ty_dyn_lim[TY_NFN];\nstatic uint16_t ty_active_dyn_deps[TY_NW];\nstatic uint32_t ty_ndyn_dep;\nstatic const struct {{ uint16_t fid; uint8_t lim; uint32_t off, len; }} ty_dt[TY_NDT+1] = {{{}{{0,0,0,0}}}};\nstatic const uint16_t ty_dtd[] = {{{dtd_str}0}};\nIBEX_ALWAYS_INLINE int ty_is_dyn(uint32_t fid, uint32_t argc) {{ return fid < TY_NFN && argc < ty_dyn_lim[fid]; }}",
            dt_entries.len(),
            dt_entries.iter().map(|s| format!("{s},")).collect::<String>()
        );
    }
    out.push_str(RUNTIME);
    if live.iter().any(|id| bodies[id].num.is_some()) {
        out.push_str(include_str!("typed_num.c"));
    }
    if plan.use_ctx {
        let rnf = cert.map_or(0, |(cp, _)| cp.root_nf);
        if rnf > 0 {
            let _ = writeln!(
                out,
                "enum {{ TY_RNF={rnf} }};\ntypedef struct {{ uint32_t young, span, root_tv; uint64_t s[TY_NC+1]; uint32_t rf[TY_RNF], rast[TY_RNF], ralen[TY_RNF]; }} TyCtx;"
            );
        } else {
            let _ = writeln!(
                out,
                "typedef struct {{ uint32_t young, span, root_tv; uint64_t s[TY_NC+1]; }} TyCtx;"
            );
        }
    }
    if any_dyn {
        let _ = writeln!(
            out,
            "TY_FASTCC TyRet ty_dyn(VmState * __restrict, uint8_t * __restrict, CallFrame *, uint64_t *, uint32_t, uint32_t, uint32_t, const uint32_t *, uint32_t);\nTY_FASTCC TyRet tg_dyn(VmState * __restrict, uint8_t * __restrict, CallFrame *, uint64_t *, uint32_t, uint32_t, uint32_t, const uint32_t *, uint32_t);"
        );
    }
    let called_by_typed: BTreeSet<u32> = live.iter().flat_map(|id| bodies[id].callees.iter().copied()).collect();
    let mut caller_count: BTreeMap<u32, usize> = BTreeMap::new();
    for &id in &live {
        for &c in &bodies[&id].callees {
            if c != id {
                *caller_count.entry(c).or_default() += 1;
            }
        }
    }
    let root_set: BTreeSet<u32> = roots.iter().copied().collect();
    let is_pure_leaf = |id: u32, max_insts: usize| -> bool {
        !bodies[&id].has_dyn
            && bodies[&id].callees.is_empty()
            && all[id as usize].as_ref().is_some_and(|fa| fa.insts.len() <= max_insts)
    };
    let is_leaf_caller = |id: u32| -> bool {
        !bodies[&id].has_dyn
            && !plan.closures.contains(&id)
            && !bodies[&id].callees.is_empty()
            && !bodies[&id].callees.contains(&id)
            && all[id as usize].as_ref().is_some_and(|fa| !plan.is_var_abi(id, fa) && fa.insts.len() <= 28)
            && bodies[&id].callees.iter().all(|&c| is_pure_leaf(c, 24))
    };
    let is_single_caller = |id: u32| -> bool {
        !bodies[&id].has_dyn
            && !plan.closures.contains(&id)
            && !root_set.contains(&id)
            && caller_count.get(&id).copied().unwrap_or(0) == 1
            && !bodies[&id].callees.contains(&id)
            && all[id as usize].as_ref().is_some_and(|fa| !plan.is_var_abi(id, fa) && fa.insts.len() <= 48)
            && bodies[&id].callees.iter().all(|&c| is_pure_leaf(c, 40) || is_leaf_caller(c) || bodies[&c].callees.len() > 1 || all[c as usize].as_ref().is_none_or(|cfa| cfa.insts.len() > 48))
    };
    let inline_callees = live.len() <= 32 && !any_dyn;
    let ty_link = |id: u32, lean: bool| -> &'static str {
        let small_helper = is_pure_leaf(id, 40) || is_leaf_caller(id) || is_single_caller(id);
        let inline_root = plan.use_ctx && lean && !called_by_typed.contains(&id);
        if inline_root || (called_by_typed.contains(&id) && ((lean && inline_callees && !plan.cyclic.contains(&id)) || small_helper)) {
            "IBEX_ALWAYS_INLINE"
        } else {
            "TY_FASTCC"
        }
    };
    let ctx_sig = if plan.use_ctx { "TyCtx * __restrict, " } else { "" };
    for &id in &live {
        if bodies[&id].num.is_some() {
            let _ = writeln!(out, "{};", proto(id, &bodies[&id], is_pure_leaf(id, 40)));
            continue;
        }
        let l_ty = ty_link(id, true);
        let l_tg = ty_link(id, false);
        let sig = if plan.is_var_abi(id, all[id as usize].as_ref().unwrap()) {
            format!("(VmState * __restrict, uint8_t * __restrict, {ctx_sig}CallFrame *, uint64_t *, uint32_t, uint32_t, const uint32_t *, uint32_t)")
        } else {
            format!("(VmState * __restrict, uint8_t * __restrict, {ctx_sig}CallFrame *, uint64_t *, uint32_t, uint32_t, uint32_t, uint32_t, uint32_t)")
        };
        let _ = writeln!(out, "{l_ty} TyRet ty_{id}{sig};");
        let _ = writeln!(out, "{l_tg} TyRet tg_{id}{sig};");
        if let Some((cp, _)) = cert
            && cp.tree.contains(&id)
        {
            let _ = writeln!(out, "{l_ty} TyRet tyc_{id}{sig};");
        }
    }
    // Each function comes twice. The lean one (`ty_`) compares only small integers inline and
    // has no call that returns into its fast path, so clang inlines it freely; the general one
    // (`tg_`) handles every number, string and object. A root starts lean and switches for
    // good at the first comparison the lean code cannot decide.
    // @ref LLP 0024#113-lean-and-general-copies — code size beats check count
    for &id in &live {
        if bodies[&id].num.is_some() {
            out.push_str(&define(id, &bodies[&id], is_pure_leaf(id, 40), root_set.contains(&id)));
            continue;
        }
        let l_ty = ty_link(id, true);
        let l_tg = ty_link(id, false);
        let link_pat = format!("TY_LINK_{id}");
        let code = unroll_self(&bodies[&id].code, id, l_tg == "TY_FASTCC" && all[id as usize].as_ref().is_some_and(|fa| fa.insts.len() <= UNROLL_MAX));
        out.push_str(&bodies[&id].code.replace(&link_pat, l_ty).replace("TYF_", "ty_").replace("TYC_", "tl_").replace("TYDYN", "ty_dyn"));
        out.push_str(&code.replace(&link_pat, l_tg).replace("TYF_", "tg_").replace("TYI_", "tgi_").replace("TYC_", "ty_").replace("TYDYN", "tg_dyn"));
        if let Some((cp, cbodies)) = cert
            && cp.tree.contains(&id)
        {
            out.push_str(&cbodies[&id].code.replace(&link_pat, l_ty).replace("TYF_", "tyc_").replace("TYC_", "tl_").replace("TYDYN", "ty_dyn"));
        }
    }
    if let Some((cp, _)) = cert {
        emit_certifier(out, cp);
    }
    if any_dyn {
        for v in ["ty", "tg"] {
            let _ = writeln!(
                out,
                "TY_FASTCC TyRet {v}_dyn(VmState * __restrict vm, uint8_t * __restrict cage, CallFrame *fp, uint64_t *regs, uint32_t budget, uint32_t fid, uint32_t cl, const uint32_t *argv, uint32_t argc) {{\n    switch (fid) {{"
            );
            for &id in &dyn_targets {
                let fa = all[id as usize].as_ref().unwrap();
                if plan.is_var_abi(id, fa) {
                    let _ = writeln!(out, "    case {id}u: return {v}_{id}(vm,cage,fp,regs,budget,cl,argv,argc);");
                } else {
                    let tv_arg = if plan.closures.contains(&id) { "cl" } else { "SV_UNDEFINED" };
                    let _ = writeln!(
                        out,
                        "    case {id}u: return {v}_{id}(vm,cage,fp,regs,budget,{tv_arg},argc>0u?argv[0]:SV_UNDEFINED,argc>1u?argv[1]:SV_UNDEFINED,argc>2u?argv[2]:SV_UNDEFINED);"
                    );
                }
            }
            let _ = writeln!(out, "    default: return (TyRet){{0u,1u,budget,0u}};\n    }}\n}}");
        }
    }
    let live_copies = || copies.iter().filter(|(id, _)| live.contains(id));
    for (id, _) in live_copies() {
        let _ = writeln!(out, "IBEX_AOT_FN_LINK int32_t {prefix}_resume_{id}(VmState *, CallFrame *, uint64_t *);");
        if all[*id as usize].as_ref().unwrap().has_loops && bodies[id].num.is_none() {
            let _ = writeln!(out, "IBEX_AOT_FN_LINK int32_t {prefix}_loop_{id}(VmState *, CallFrame *, uint64_t *);");
        }
    }
    out.push_str("static int32_t ty_continue(VmState *vm, CallFrame *f, uint64_t *ret) {\n    switch (f->fn_id) {\n");
    for (id, _) in live_copies() {
        let _ = writeln!(out, "    case {id}: return {prefix}_resume_{id}(vm, f, ret);");
    }
    out.push_str("    }\n    __builtin_unreachable();\n}\n");
    let again: Vec<(usize, u32)> = roots.iter().copied().enumerate().filter(|(_, id)| bodies[id].num.is_some()).collect();
    for (_, id) in &again {
        let _ = writeln!(out, "static int32_t ty_again_{id}(VmState *vm, CallFrame *fp, uint64_t *out_ret);");
    }
    out.push_str("static int32_t ty_reenter(VmState *vm, CallFrame *f, uint64_t *ret) {\n    (void)ret;\n    if(!TY_LOCK()){vm->funcs[f->fn_id].init_data=TY_REFILL;return INT32_MIN;}\n    uint64_t fuel=ty_fuel(vm); int32_t st=INT32_MIN;\n    switch(f->fn_id){\n");
    for (r, id) in &again {
        let _ = writeln!(out, "    case {id}: ty_cur=&ty_stat[{r}]; ty_cur->misses=0u; st=ty_again_{id}(vm,f,ret); break;");
    }
    out.push_str("    }\n    ty_settle(&vm->funcs[f->fn_id],st,ty_fuel(vm)-fuel);\n    TY_UNLOCK();\n    return st;\n}\n");
    for (_, (text, _)) in live_copies() {
        out.push_str(text);
    }
    let fix_va = if plan.varargs.is_empty() {
        "if(__builtin_expect(ty_nlazy!=0u,0)){ty_flush_lazy(vm);if(vm->status==DISPATCH_OOM)return DISPATCH_OOM;}".to_owned()
    } else {
        "if(__builtin_expect(ty_van!=0u,0)){ibex_aot_ty_fix_varargs(vm,ty_vaf,&ty_van);if(vm->status==DISPATCH_OOM||(t.st!=2u&&vm->status!=DISPATCH_OK)){ty_nlazy=0u;return vm->status;}}if(__builtin_expect(ty_nlazy!=0u,0)){ty_flush_lazy(vm);if(vm->status==DISPATCH_OOM)return DISPATCH_OOM;}".to_owned()
    };
    for (r, id) in roots.into_iter().enumerate() {
        let fa = all[id as usize].as_ref().unwrap();
        let (mut tree, mut todo) = (BTreeSet::new(), vec![id]);
        let root_has_dyn = any_dyn_root(id);
        let nd = u8::from(root_has_dyn);
        while let Some(f) = todo.pop() {
            if tree.insert(f) {
                todo.extend(&bodies[&f].callees);
            }
        }
        let deps = collect_deps(&tree);
        let _ = writeln!(
            out,
            "static const uint16_t ty_dep_{id}[]={{{}0}};\nenum {{ TY_DEPS_{id}={} }};",
            deps.iter().map(|w| format!("{w},")).collect::<String>(),
            deps.len()
        );
        let _ = writeln!(graph.decls, "IBEX_AOT_FN_LINK int32_t {prefix}_ty_root_{id}(VmState *, CallFrame *, uint64_t *);");
        // A full nursery has no room for fractional arguments. It is no wrong guess, so the next call tries again.
        // As many arguments as entry takes: more than that, and it refuses anyway.
        let params = if plan.varargs.contains_key(&id) { let lim = fa.meta.num_regs.min(16); format!("(fp->argc<{lim}u?fp->argc:{lim}u)") } else { fa.meta.num_params.to_string() };
        // A pass of a loop costs one unit of fuel. The price of an entry was measured on walks of up to 16 instructions.
        let pass = fa.insts.iter().filter_map(|i| {
            let top = fa.insts.binary_search_by_key(&i.op.jump_target().filter(|&t| t <= i.pc)?, |j| j.pc).ok()?;
            Some(fa.insts[top..].iter().take_while(|j| j.pc <= i.pc).count() / 8)
        }).min().unwrap_or(1).clamp(1, 8);
        let _ = writeln!(
            out,
            "static int32_t ty_try_{id}(VmState *vm, CallFrame *fp, uint64_t *out_ret);
IBEX_AOT_FN_LINK __attribute__((noinline)) int32_t {prefix}_ty_root_{id}(VmState *vm, CallFrame *fp, uint64_t *out_ret) {{
    if(ty_no_room(vm,fp->regs,{params})||!TY_LOCK())return INT32_MIN;
    uint64_t fuel=ty_fuel(vm);
    ty_cur=&ty_stat[{r}]; ty_cur->misses=0u;
    int32_t st=ty_try_{id}(vm,fp,out_ret);
    ty_settle(&vm->funcs[{id}],st,(ty_fuel(vm)-fuel)*{pass}u);
    TY_UNLOCK();
    return st==TY_EXIT?ty_resume(vm,fp,out_ret):st;
}}"
        );
        if bodies[&id].num.is_some() {
            let class = plan.classes.iter().position(|c| c.methods.values().any(|m| m.1 == id)).expect("a method");
            let args = tree.iter().fold(0, |m, f| m | args_of(&bodies[f]));
            out.push_str(&entry(plan, id, args, class));
            continue;
        }
        let is_var = plan.is_var_abi(id, fa);
        let ctx_setup = if plan.use_ctx {
            let root_tv_expr = if !is_var && plan.owner.get(&id).copied() == plan.root_cls && plan.root_cls.is_some() {
                "tv"
            } else {
                "SV_EMPTY"
            };
            format!(
                "TyCtx ctx; ctx.young=vm->nursery_start; ctx.span=vm->nursery_size; ctx.root_tv={root_tv_expr}; for(unsigned c_=0;c_<TY_NC;c_++)ctx.s[c_]=ty_s[c_]; "
            )
        } else {
            String::new()
        };
        let ctx_call = if plan.use_ctx { "&ctx," } else { "" };
        for v in ["ty", "tg"] {
            if is_var {
                let _ = writeln!(
                    out,
                    "static __attribute__((noinline)) TyRet {v}r_{id}(VmState *vm, CallFrame *fp, uint32_t cl, const uint32_t *a, uint32_t argc) {{ {ctx_setup}return {v}_{id}(vm,vm->cage_base,{ctx_call}fp,fp->regs,vm->fuel_budget_left,cl,a,argc); }}"
                );
            } else {
                let _ = writeln!(
                    out,
                    "static __attribute__((noinline)) TyRet {v}r_{id}(VmState *vm, CallFrame *fp, uint32_t tv, const uint32_t *a) {{ {ctx_setup}return {v}_{id}(vm,vm->cage_base,{ctx_call}fp,fp->regs,vm->fuel_budget_left,tv,a[0],a[1],a[2]); }}"
                );
            }
        }
        let is_cert_root = cert.is_some_and(|(cp, _)| cp.root_id == id);
        if is_cert_root {
            let cp = cert.unwrap().0;
            if cp.root_nf > 0 {
                let mut arr_init = String::new();
                for (k, &sp) in cp.specs[cp.root_cls].iter().enumerate() {
                    if matches!(sp, FieldSpec::ArrOfFixed(_)) {
                        let _ = write!(
                            arr_init,
                            "{{uint32_t st_=rd_u32(cage+ctx.rf[{k}]+12u);ctx.rast[{k}]=st_;ctx.ralen[{k}]=rd_u32(cage+st_+8u);}}"
                        );
                    }
                }
                let _ = writeln!(
                    out,
                    "static __attribute__((noinline)) TyRet tycr_{id}(VmState *vm, CallFrame *fp, uint32_t tv, const uint32_t *a) {{ uint8_t *cage=vm->cage_base; {ctx_setup}for(unsigned k_=0u;k_<TY_RNF;k_++)ctx.rf[k_]=rd_u32(cage+tv+OFF_OBJ_SLOTS+4u*k_);{arr_init}TyRet _r=tyc_{id}(vm,cage,{ctx_call}fp,fp->regs,vm->fuel_budget_left,tv,a[0],a[1],a[2]);for(unsigned k_=0u;k_<TY_RNF;k_++)memcpy(vm->cage_base+tv+OFF_OBJ_SLOTS+4u*k_,&ctx.rf[k_],4);return _r; }}"
                );
            } else {
                let _ = writeln!(
                    out,
                    "static __attribute__((noinline)) TyRet tycr_{id}(VmState *vm, CallFrame *fp, uint32_t tv, const uint32_t *a) {{ {ctx_setup}return tyc_{id}(vm,vm->cage_base,{ctx_call}fp,fp->regs,vm->fuel_budget_left,tv,a[0],a[1],a[2]); }}"
                );
            }
        }
        let fuel_guard = plan.batch_need.get(&id).map_or_else(String::new, |need| {
            format!(
                "if(__builtin_expect(vm->fuel_budget_left<={need}u,0)){{uint32_t nb_=ibex_aot_refill_fuel(vm,vm->fuel_budget_left,{need}u);if(!nb_)return INT32_MIN;vm->fuel_budget_left=nb_;}}\n    "
            )
        });
        if is_var {
            if plan.varargs.contains_key(&id) {
                let lim = fa.meta.num_regs.min(16);
                let _ = writeln!(
                    out,
                    "static int32_t ty_try_{id}(VmState *vm, CallFrame *fp, uint64_t *out_ret) {{
    uint32_t a[16]; uint32_t argc=fp->argc;
    if(argc>{lim}u||!ty_fast(vm,fp,ty_dep_{id},TY_DEPS_{id},{nd}))return INT32_MIN;
    for(uint32_t i=0;i<argc;i++)if(!try_pack_sv_fast(vm,vm->cage_base,fp->regs[i],&a[i]))return INT32_MIN;
    {fuel_guard}
    TyRet t=ty_stat[{r}].general?tgr_{id}(vm,fp,(uint32_t)fp->closure,a,argc):tyr_{id}(vm,fp,(uint32_t)fp->closure,a,argc);
    if(!t.st){{vm->fuel_budget_left=t.b;*out_ret=unpack_sv(vm->cage_base,t.v);return DISPATCH_OK;}}
    {fix_va}return t.st==2u?vm->status:TY_EXIT;
}}"
                );
            } else {
                let np = fa.meta.num_params.max(1);
                let args: String = (0..fa.meta.num_params).map(|k| format!("||!try_pack_sv_fast(vm,vm->cage_base,fp->regs[{k}],&a[{k}])")).collect();
                let _ = writeln!(
                    out,
                    "static int32_t ty_try_{id}(VmState *vm, CallFrame *fp, uint64_t *out_ret) {{
    uint32_t a[{np}]={{SV_UNDEFINED}};
    if(!ty_fast(vm,fp,ty_dep_{id},TY_DEPS_{id},{nd}){args})return INT32_MIN;
    {fuel_guard}
    TyRet t=ty_stat[{r}].general?tgr_{id}(vm,fp,(uint32_t)fp->closure,a,{}u):tyr_{id}(vm,fp,(uint32_t)fp->closure,a,{}u);
    if(!t.st){{vm->fuel_budget_left=t.b;*out_ret=unpack_sv(vm->cage_base,t.v);return DISPATCH_OK;}}
    {fix_va}return t.st==2u?vm->status:TY_EXIT;
}}",
                    fa.meta.num_params, fa.meta.num_params
                );
            }
            continue;
        }
        let args: String = (0..fa.meta.num_params).map(|k| format!("||!try_pack_sv_fast(vm,vm->cage_base,fp->regs[{k}],&a[{k}])")).collect();
        let mut pchecks = String::new();
        if let Some(pfs) = plan.param_facts.get(&id) {
            for (k, &m) in pfs.iter().enumerate() {
                if m == 0 || k >= usize::from(fa.meta.num_params) {
                    continue;
                }
                let cls = m & !NULLISH;
                let c = cls.trailing_zeros() as usize;
                let nul = m & NULLISH;
                let nul_ok = match (nul & NULL_BIT != 0, nul & UNDEF_BIT != 0) {
                    (true, true) => format!("a[{k}]==SV_NULL||a[{k}]==SV_UNDEFINED"),
                    (true, false) => format!("a[{k}]==SV_NULL"),
                    (false, true) => format!("a[{k}]==SV_UNDEFINED"),
                    (false, false) => "0".to_owned(),
                };
                let _ = writeln!(
                    pchecks,
                    "    if(!({nul_ok})){{if((a[{k}]&7u)||!a[{k}])return INT32_MIN;uint64_t qp_=ty_shape(vm->cage_base,a[{k}]);while(!(qp_==ty_s[{c}]))if(!ty_learn(vm,a[{k}],qp_,{}u))return INT32_MIN;}}",
                    1u32 << c
                );
            }
        }
        let Some(&c) = plan.owner.get(&id) else {
            let tv_arg = if plan.closures.contains(&id) { "(uint32_t)fp->closure" } else { "SV_UNDEFINED" };
            let _ = writeln!(
                out,
                "static int32_t ty_try_{id}(VmState *vm, CallFrame *fp, uint64_t *out_ret) {{
    uint32_t a[3]={{SV_UNDEFINED,SV_UNDEFINED,SV_UNDEFINED}};
    if(!ty_fast(vm,fp,ty_dep_{id},TY_DEPS_{id},{nd}){args})return INT32_MIN;
{pchecks}    {fuel_guard}
    TyRet t=ty_stat[{r}].general?tgr_{id}(vm,fp,{tv_arg},a):tyr_{id}(vm,fp,{tv_arg},a);
    if(!t.st){{vm->fuel_budget_left=t.b;*out_ret=unpack_sv(vm->cage_base,t.v);return DISPATCH_OK;}}
    {fix_va}return t.st==2u?vm->status:TY_EXIT;
}}"
            );
            continue;
        };
        let call_expr = if is_cert_root {
            format!("(!ty_stat[{r}].general&&ty_certify_{id}(vm,tv))?tycr_{id}(vm,fp,tv,a):(ty_stat[{r}].general?tgr_{id}(vm,fp,tv,a):tyr_{id}(vm,fp,tv,a))")
        } else {
            format!("ty_stat[{r}].general?tgr_{id}(vm,fp,tv,a):tyr_{id}(vm,fp,tv,a)")
        };
        let _ = writeln!(
            out,
            "static int32_t ty_try_{id}(VmState *vm, CallFrame *fp, uint64_t *out_ret) {{
    uint32_t tv, a[3]={{SV_UNDEFINED,SV_UNDEFINED,SV_UNDEFINED}};
    if(!ty_fast(vm,fp,ty_dep_{id},TY_DEPS_{id},{nd})||!pack_sv_noalloc(fp->this_val,&tv){args})return INT32_MIN;
    if((tv&7u)||!tv)return INT32_MIN;
    uint64_t q=ty_shape(vm->cage_base,tv);
    while(!({}))if(!ty_learn(vm,tv,q,{}u))return INT32_MIN;
{pchecks}    {fuel_guard}
    TyRet t={call_expr};
    if(!t.st){{vm->fuel_budget_left=t.b;*out_ret=unpack_sv(vm->cage_base,t.v);return DISPATCH_OK;}}
    {fix_va}return t.st==2u?vm->status:TY_EXIT;
}}",
            if plan.fixed(c) {
                format!("q==ty_s[{c}]")
            } else {
                format!("ty_ec[ty_qe(q)]=={}u", c + 1)
            },
            1u32 << c
        );
    }
    out.push_str("#pragma GCC diagnostic pop\n");
    graph
}

/// Bytecode instructions up to which a self-recursive function is unrolled once.
const UNROLL_MAX: usize = 128;

/// A function that calls itself gets an always-inline copy for those calls, whose own
/// recursive calls go back to the function: every second level of the recursion (the leaves of
/// a unification or a rewrite) costs no call. Only the general copies, where Boyer runs.
/// @ref LLP 0024#113-lean-and-general-copies — half the calls of a recursion
fn unroll_self(code: &str, id: u32, ok: bool) -> String {
    let (head, call) = (format!("TY_LINK_{id} TyRet TYF_{id}("), format!("TYF_{id}("));
    if !ok || !code.starts_with(&head) || !code[head.len()..].contains(&call) {
        return code.to_owned();
    }
    let inner = code.replacen(&head, &format!("IBEX_ALWAYS_INLINE TyRet TYI_{id}("), 1);
    format!("{inner}{head}{}", code[head.len()..].replace(&call, &format!("TYI_{id}(")))
}

/// A value a constructor stores: its `k`-th argument or a constant `SmallValue`.
#[derive(Clone, Copy)]
pub(crate) enum Src {
    Arg(u8),
    Const(u32),
}

pub(crate) fn smi(v: i32) -> Option<u32> {
    (-268_435_456..=268_435_455).contains(&v).then_some(((v as u32) << 3) | 4)
}

/// What a straight-line constructor (`this.f = <argument or constant>` for each of its fields in
/// order, then `return`) stores, so typed code can build the instance without calling it.
pub(crate) fn ctor_inits(fa: &FuncAnalysis, class: &crate::closed_world::Class<'_>) -> Option<Vec<Src>> {
    use crate::analyze::DecodedOp::*;
    let (mut this, mut consts, mut out) = (None, [None; 256], Vec::new());
    for i in &fa.insts {
        match i.op {
            LoadThis(d) => this = Some(d),
            LoadNull(d) => consts[d as usize] = Some(23),
            LoadUndef(d) => consts[d as usize] = Some(15),
            LoadTrue(d) => consts[d as usize] = Some(39),
            LoadFalse(d) => consts[d as usize] = Some(31),
            LoadZero(d) => consts[d as usize] = Some(4),
            LoadI8 { dst, imm } => consts[dst as usize] = smi(i32::from(imm)),
            LoadI32 { dst, imm } => consts[dst as usize] = smi(imm),
            PutById { obj, val, atom, .. } if Some(obj) == this && class.fields.get(out.len()).is_some_and(|f| f.1 == atom) => {
                out.push(match consts[val as usize] {
                    Some(v) => Src::Const(v),
                    None if u16::from(val) < fa.meta.num_params => Src::Arg(val),
                    None => return None,
                });
            }
            RetUndef => return (out.len() == class.base).then_some(out),
            _ => return None,
        }
    }
    None
}

pub(crate) fn tagged_fill(fa: &FuncAnalysis) -> Option<u8> {
    use crate::analyze::{CountedLoop, TopTest, op_use_def};
    if fa.counted_loops.len() != 1 {
        return None;
    }
    let CountedLoop::TypedNumericLoop {
        top_test: Some(TopTest::Length(obj)),
        arr_regs,
        math_calls,
        ..
    } = fa.counted_loops.values().next()?
    else {
        return None;
    };
    (arr_regs.as_slice() == [(*obj, true)]
        && math_calls.is_empty()
        && u16::from(*obj) < fa.meta.num_params
        && !fa
            .insts
            .iter()
            .any(|i| op_use_def(i.op, fa.meta.num_regs).1.contains(*obj)))
    .then_some(*obj)
}

/// Detect functions whose rest array / `arguments` object never escapes and is only read via
/// `.length` and `[i]`, so typed code can keep arguments on the stack without allocating.
pub(crate) fn vararg_info(fa: &FuncAnalysis) -> Option<VarargInfo> {
    use crate::analyze::{DecodedOp::*, op_use_def};
    if fa.meta.num_params != 0 || fa.meta.num_upvalues != 0 || fa.meta.num_regs > 40 {
        return None;
    }
    let NewRestArray { dst: r_rest, start: 0 } = fa.insts.first()?.op else { return None };
    let (start_pos, is_args, init_reg) = match (fa.insts.get(1), fa.insts.get(2)) {
        (Some(i1), Some(i2))
            if !fa.label_pcs.contains(&i1.pc)
                && !fa.label_pcs.contains(&i2.pc)
                && matches!(i1.op, Mov { src, .. } if src == r_rest)
                && matches!(i2.op, CallBuiltin { bid: 502, base, argc: 1, .. } if matches!(i1.op, Mov { dst, .. } if dst == base)) =>
        {
            let Mov { dst: r_tmp, .. } = i1.op else { unreachable!() };
            let CallBuiltin { dst: r_args, .. } = i2.op else { unreachable!() };
            let after = fa.live_after[2];
            if (r_rest != r_args && after.contains(r_rest)) || (r_tmp != r_args && after.contains(r_tmp)) {
                return None;
            }
            (3, true, r_args)
        }
        _ => (1, false, r_rest),
    };
    let n = fa.meta.num_regs;
    let mut va_regs = BTreeSet::new();
    va_regs.insert(init_reg);
    loop {
        let before = va_regs.len();
        for i in &fa.insts[start_pos..] {
            if let Mov { dst, src } = i.op
                && va_regs.contains(&src)
            {
                va_regs.insert(dst);
            }
        }
        if va_regs.len() == before {
            break;
        }
    }
    for i in &fa.insts[start_pos..] {
        if matches!(i.op, NewRestArray { .. } | CallBuiltin { .. }) {
            return None;
        }
        let (uses, defs) = op_use_def(i.op, n);
        for &r in &va_regs {
            if defs.contains(r) && !matches!(i.op, Mov { dst, src } if dst == r && va_regs.contains(&src)) {
                return None;
            }
            if uses.contains(r) {
                let ok = match i.op {
                    Mov { src, .. } => src == r,
                    GetLength { obj, .. } => obj == r,
                    GetByVal { obj, key, .. } => obj == r && key != r,
                    GetByIdx { obj, .. } => obj == r,
                    _ => false,
                };
                if !ok {
                    return None;
                }
            }
        }
    }
    Some(VarargInfo { start_pos, is_args, va_regs })
}

pub(crate) fn basic(fa: &FuncAnalysis, allow_upvals: bool, allow_varargs: bool) -> bool {
    let need_argc = fa.meta.flags & ibex_bc::FUNC_FLAG_NEEDS_ARGC != 0;
    fa.meta.num_params <= 10
        && fa.meta.num_regs <= 40
        && (allow_upvals && fa.meta.num_upvalues <= 20 || fa.meta.num_upvalues == 0)
        && fa.handlers.is_empty()
        && fa.meta.flags
            & (ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR | ibex_bc::FUNC_FLAG_CLASS_CTOR)
            == 0
        && (!need_argc || (allow_varargs && vararg_info(fa).is_some()))
}

/// Per instruction: does every path from it throw? An unsupported one is fine there, it deopts.
pub(crate) fn cold(fa: &FuncAnalysis) -> Vec<bool> {
    let mut cold = vec![false; fa.insts.len()];
    let mut after = false;
    for (j, i) in fa.insts.iter().enumerate().rev() {
        cold[j] = match i.op {
            Throw(_) => true,
            Ret(_) | RetUndef => false,
            op => {
                let jumps = matches!(op, Jmp { .. } | Jmp32 { .. });
                (jumps || after)
                    && op
                        .jump_target()
                        .is_none_or(|t| t > i.pc && cold[fa.pc_to_idx[&t]])
            }
        };
        after = cold[j];
    }
    cold
}

pub(crate) fn callee_site(fa: &FuncAnalysis, pos: usize, dst: u8, obj: u8) -> Option<usize> {
    use crate::analyze::{DecodedOp::*, op_use_def};
    for (j, i) in fa.insts.iter().enumerate().skip(pos + 1) {
        let (uses, defs) = op_use_def(i.op, fa.meta.num_regs);
        if i.op.jump_target().is_some() || fa.label_pcs.contains(&i.pc) || defs.contains(obj) {
            return None;
        }
        if uses.contains(dst) || defs.contains(dst) {
            return matches!(i.op, CallThis1 { callee, this_r, .. } | CallThis2 { callee, this_r, .. }
                if callee == dst && this_r == obj)
            .then_some(j);
        }
    }
    None
}

pub(crate) fn callee_only(fa: &FuncAnalysis, pos: usize, dst: u8) -> bool {
    use crate::analyze::{DecodedOp::*, op_use_def};
    for (j, i) in fa.insts.iter().enumerate().skip(pos + 1) {
        let (uses, defs) = op_use_def(i.op, fa.meta.num_regs);
        if i.op.jump_target().is_some() || fa.label_pcs.contains(&i.pc) {
            return false;
        }
        if uses.contains(dst) {
            let only = match i.op {
                Call0 { callee, .. } => callee == dst,
                Call1 { callee, a0, .. } => callee == dst && a0 != dst,
                Call2 { callee, a0, a1, .. } => callee == dst && a0 != dst && a1 != dst,
                Call3 { callee, a0, a1, a2, .. } => callee == dst && ![a0, a1, a2].contains(&dst),
                Call { base, argc, .. } => base == dst && !(base + 1..base + 2 + argc).contains(&dst),
                Construct { base, argc, .. } => base == dst && !(base + 1..base + 2 + argc).contains(&dst),
                InstanceOf { lhs, rhs, .. } => rhs == dst && lhs != dst,
                GetById { obj, .. } => obj == dst,
                _ => false,
            };
            return only && (!fa.live_after[j].contains(dst) || defs.contains(dst));
        }
        if defs.contains(dst) {
            return true;
        }
    }
    true
}

pub(crate) fn preds(fa: &FuncAnalysis) -> Vec<Vec<usize>> {
    use crate::analyze::DecodedOp::*;
    let mut p = vec![Vec::new(); fa.insts.len()];
    for (i, inst) in fa.insts.iter().enumerate() {
        if let Some(t) = inst.op.jump_target().and_then(|pc| fa.pc_to_idx.get(&pc)) {
            p[*t].push(i);
        }
        if i + 1 < fa.insts.len() && !matches!(inst.op, Jmp { .. } | Jmp32 { .. } | Ret(_) | RetUndef | Throw(_)) {
            p[i + 1].push(i);
        }
    }
    p
}

pub(crate) fn global_def(fa: &FuncAnalysis, preds: &[Vec<usize>], at: usize, reg: u8) -> Option<u16> {
    use crate::analyze::{DecodedOp::*, op_use_def};
    // Instruction zero also has the external entry as a predecessor.
    if at == 0 { return None; }
    let (mut todo, mut seen, mut atom) = (preds[at].clone(), BTreeSet::new(), None);
    while let Some(i) = todo.pop() {
        if !seen.insert(i) {
            continue;
        }
        if op_use_def(fa.insts[i].op, fa.meta.num_regs).1.contains(reg) {
            match fa.insts[i].op {
                GetGlobalById { atom: a, .. } if atom.is_none_or(|x| x == a) => atom = Some(a),
                _ => return None,
            }
        } else if i == 0 {
            return None;
        } else {
            todo.extend(&preds[i]);
        }
    }
    atom
}

/// Compute fuel batching bounds for acyclic typed functions reachable from loop roots.
pub(crate) fn compute_batch_need(
    bodies: &BTreeMap<u32, Body>,
    all: &[Option<FuncAnalysis>],
    cyclic: &BTreeSet<u32>,
) -> BTreeMap<u32, u32> {
    use crate::analyze::DecodedOp::*;
    fn calc(
        id: u32,
        bodies: &BTreeMap<u32, Body>,
        all: &[Option<FuncAnalysis>],
        cyclic: &BTreeSet<u32>,
            memo: &mut BTreeMap<u32, Option<u32>>,
    ) -> Option<u32> {
        if let Some(&v) = memo.get(&id) {
            return v;
        }
        if cyclic.contains(&id) || bodies[&id].has_dyn {
            memo.insert(id, None);
            return None;
        }
        let fa = all[id as usize].as_ref()?;
        let mut max_callee = 0u32;
        for &c in &bodies[&id].callees {
            max_callee = max_callee.max(calc(c, bodies, all, cyclic, memo)?);
        }
        let call_sites = fa
            .insts
            .iter()
            .filter(|i| {
                matches!(
                    i.op,
                    CallProp0 { .. } | CallProp1 { .. } | CallProp2 { .. } | CallThis1 { .. } | CallThis2 { .. }
                        | Call0 { .. } | Call1 { .. } | Call2 { .. } | Call3 { .. } | Call { .. } | Construct { .. }
                )
            })
            .count() as u32;
        let bound = call_sites.saturating_mul(1u32.saturating_add(max_callee));
        let res = (bound <= 128).then_some(bound);
        memo.insert(id, res);
        res
    }
    let pre_roots: Vec<u32> = bodies.keys().copied().filter(|&id| all[id as usize].as_ref().unwrap().has_loops).collect();
    let roots: BTreeSet<u32> = pre_roots.iter().copied().collect();
    let reach = |from: &mut dyn Iterator<Item = u32>| {
        let (mut seen, mut todo): (BTreeSet<u32>, Vec<u32>) = (BTreeSet::new(), from.collect());
        while let Some(f) = todo.pop() {
            if seen.insert(f) {
                todo.extend(&bodies[&f].callees);
            }
        }
        seen
    };
    // A nested loop can spend the caller's remaining credit on backedges,
    // even if its own body makes zero calls. Its refill must also cover the
    // caller's unchecked continuation. If another entry path cannot batch,
    // disable all roots that share this loop, including transitive sharers.
    let mut memo = BTreeMap::new();
    let mut bounds = BTreeMap::new();
    for &r in &pre_roots {
        if let Some(b) = calc(r, bodies, all, cyclic, &mut memo) {
            bounds.insert(r, b);
        }
    }
    // Trees of roots with a bound stay small, so only they are walked one by one.
    let trees: BTreeMap<u32, BTreeSet<u32>> = bounds.keys().map(|&r| (r, reach(&mut [r].into_iter()))).collect();
    let unbounded = loop {
        let unbounded = reach(&mut pre_roots.iter().copied().filter(|r| !bounds.contains_key(r)));
        // A root another root without a bound reaches makes every root that calls it lose its bound.
        let shared: Vec<u32> = bounds.keys().copied().filter(|q| trees[q].iter().any(|f| roots.contains(f) && unbounded.contains(f))).collect();
        if shared.is_empty() {
            break unbounded;
        }
        for q in shared {
            bounds.remove(&q);
        }
    };
    let mut out = BTreeMap::new();
    for (q, &need) in &bounds {
        for &f in &trees[q] {
            if need > 0 && !unbounded.contains(&f) {
                let e = out.entry(f).or_insert(0);
                *e = need.max(*e);
            }
        }
    }
    out
}

/// Emit the typed functions, the copies of ordinary code they fall back to, and an entry for each
/// one with a loop.
pub(crate) fn helpers(
    prefix: &str,
    view: &ModuleView<'_>,
    compiled: &[bool],
    special_loop: impl Fn(&FuncAnalysis) -> bool,
    ordinary: impl Fn() -> usize,
    copy: impl Fn(u32, Start) -> String,
) -> Graph {
    let all: Vec<Option<FuncAnalysis>> = (0..view.header.num_functions).map(|id| analyze_function(view, id).ok()).collect();
    // Ordinary code keeps a loop it already replaces with a faster one.
    let usable = |fa: &FuncAnalysis| compiled[fa.fn_id as usize] && !(fa.has_loops && special_loop(fa));
    let mut classes = closed_world::classes(view, &all);
    if classes.len() > 30 {
        closed_world::drop_literal(&mut classes);
    }
    if classes.len() > 30 {
        return Graph::default();
    }
    for c in &mut classes {
        c.fields.truncate(48);
        c.base = c.base.min(48);
    }
    let mut owner = BTreeMap::new();
    let mut shared = BTreeSet::new();
    for (c, class) in classes.iter().enumerate() {
        for &(_, id) in class.methods.values() {
            if owner.insert(id, c).is_some() {
                shared.insert(id);
            }
        }
    }
    owner.retain(|id, _| {
        !shared.contains(id)
            && all[*id as usize]
                .as_ref()
                .is_some_and(|fa| fa.meta.num_params <= 3 && basic(fa, false, false) && usable(fa))
    });
    let gfuns = closed_world::global_funcs(view, &all);
    let ctors: BTreeSet<u32> = classes.iter().map(|c| c.ctor).collect();
    let plain: BTreeSet<u32> = gfuns
        .values()
        .copied()
        .filter(|f| !owner.contains_key(f) && !ctors.contains(f))
        .filter(|&f| all.get(f as usize).and_then(|a| a.as_ref()).is_some_and(|fa| basic(fa, false, true) && usable(fa)))
        .collect();
    let mut closures = BTreeSet::new();
    for fa in all.iter().flatten() {
        for i in &fa.insts {
            if let NewClosure { fn_id, .. } | NewClosure1 { fn_id, .. } = i.op {
                let fid = u32::from(fn_id);
                if !owner.contains_key(&fid)
                    && !plain.contains(&fid)
                    && !ctors.contains(&fid)
                    && all.get(fid as usize).and_then(|a| a.as_ref()).is_some_and(|cfa| basic(cfa, true, true) && usable(cfa))
                {
                    closures.insert(fid);
                }
            }
        }
    }
    if classes.is_empty() && plain.is_empty() && closures.is_empty() {
        return Graph::default();
    }
    let all_ids = |owner: &BTreeMap<u32, usize>, plain: &BTreeSet<u32>, closures: &BTreeSet<u32>| -> Vec<u32> {
        owner.keys().chain(plain).chain(closures).copied().collect()
    };
    let mut varargs = BTreeMap::new();
    let mut num_regs = BTreeMap::new();
    let mut num_params = BTreeMap::new();
    for id in all_ids(&owner, &plain, &closures) {
        let fa = all[id as usize].as_ref().unwrap();
        num_regs.insert(id, fa.meta.num_regs);
        num_params.insert(id, fa.meta.num_params);
        if fa.meta.flags & ibex_bc::FUNC_FLAG_NEEDS_ARGC != 0
            && let Some(va) = vararg_info(fa)
        {
            varargs.insert(id, va);
        }
    }
    let mut types = Types::infer(view, &all, &classes);
    let flows = all.iter().flatten().map(|fa| (fa.fn_id, types.flow(view, &classes, fa))).collect();
    let mut writes: BTreeMap<u32, BTreeSet<&[u8]>> = BTreeMap::new();
    let mut calls: BTreeMap<u32, BTreeSet<&[u8]>> = BTreeMap::new();
    for id in all_ids(&owner, &plain, &closures) {
        let fa = all[id as usize].as_ref().unwrap();
        for i in &fa.insts {
            match i.op {
                PutById { atom, .. } => writes.entry(id).or_default().extend(name(view, u32::from(atom))),
                GetById { atom, .. } | GetGlobalById { atom, .. } | CallProp0 { atom, .. } | CallProp1 { atom, .. } | CallProp2 { atom, .. } => {
                    calls.entry(id).or_default().extend(name(view, u32::from(atom)));
                }
                _ => {}
            }
        }
        writes.entry(id).or_default();
    }
    loop {
        let mut grown = false;
        for (&id, names) in &calls {
            let funs = names.iter().filter_map(|n| gfuns.get(n).copied());
            for class in classes.iter().map(Some).chain([None]) {
                let callees: Vec<u32> = match class {
                    Some(class) => names.iter().filter_map(|n| class.methods.get(n)).map(|m| m.1).collect(),
                    None => funs.clone().collect(),
                };
                for callee in callees {
                    let more: Vec<&[u8]> = writes.get(&callee).into_iter().flatten().copied().collect();
                    let mine = writes.get_mut(&id).unwrap();
                    let before = mine.len();
                    mine.extend(more);
                    grown |= mine.len() != before;
                }
            }
        }
        if !grown {
            break;
        }
    }
    let cyclic: BTreeSet<u32> = all_ids(&owner, &plain, &closures).into_iter().collect();
    let mut gidx = BTreeMap::new();
    let methods: BTreeSet<u32> = classes.iter().flat_map(|c| c.methods.values().map(|m| m.1).chain([c.ctor, c.init])).chain(all_ids(&owner, &plain, &closures)).collect();
    for id in methods {
        let Some(fa) = &all[id as usize] else { continue };
        for i in &fa.insts {
            if let GetGlobalById { atom, .. } | PutGlobalById { atom, .. } = i.op {
                let k = classes.len() + gidx.len();
                gidx.entry(atom).or_insert(k);
            }
        }
    }
    let inits = classes
        .iter()
        .enumerate()
        .filter_map(|(c, class)| Some((c, ctor_inits(all.get(class.ctor as usize)?.as_ref()?, class)?)))
        .collect();
    let mut plan = Plan {
        view,
        consts: closed_world::global_consts(view, &all),
        classes,
        owner,
        plain,
        closures,
        guesses: crate::typed_cells::cell_guesses(&all),
        varargs,
        num_regs,
        num_params,
        gfuns,
        gidx,
        flows,
        writes,
        cyclic,
        batch_need: BTreeMap::new(),
        ret_facts: BTreeMap::new(),
        param_facts: BTreeMap::new(),
        use_ctx: false,
        root_cls: None,
        inits,
        num: BTreeMap::new(),
    };
    let mut sites = Sites::default();
    let num = plan.num_bodies(&all, &types, &mut sites, usable);
    let num_cyclic = std::mem::take(&mut plan.cyclic);
    plan.cyclic.extend(all_ids(&plan.owner, &plan.plain, &plan.closures));
    plan.owner.retain(|id, _| !num.contains_key(id));
    let mut bodies: BTreeMap<u32, Body>;
    loop {
        bodies = BTreeMap::new();
        let ids = all_ids(&plan.owner, &plan.plain, &plan.closures);
        for &id in &ids {
            match plan.body(all[id as usize].as_ref().unwrap(), None) {
                Some(b) => drop(bodies.insert(id, b)),
                None => {
                    plan.owner.remove(&id);
                    plan.plain.remove(&id);
                    plan.closures.remove(&id);
                    plan.varargs.remove(&id);
                }
            }
        }
        if bodies.len() != ids.len() {
            continue;
        }
        // A possible typed array hoist can also describe virtual arguments
        // or a normal array. Preserve ordinary scalar loops even when called
        // by another graph. Real typed arrays exit before the indexed access.
        let scalar = |id: &u32| {
            let b = &bodies[id];
            b.classes == 0 && !b.has_dyn && plan.plain.contains(id) && !plan.varargs.contains_key(id)
        };
        let excluded: Vec<_> = bodies
            .iter()
            .filter_map(|(&id, b)| {
                let fa = all[id as usize].as_ref()?;
                (fa.has_loops
                    && scalar(&id)
                    && b.callees.iter().all(|c| scalar(c) && bodies[c].callees.is_empty())
                    && !crate::ta_opt::plan_ta_opt(fa).loops.is_empty())
                .then_some(id)
            })
            .collect();
        if excluded.is_empty() {
            break;
        }
        for id in excluded {
            plan.plain.remove(&id);
        }
    }

    let any_dyn = bodies.values().any(|b| b.has_dyn);
    // A named call may itself dispatch through an argument or captured
    // closure. Propagate its possible writes through the actual call edges,
    // including directly resolved local closures absent from the name map.
    let all_writes: BTreeSet<_> = plan.writes.values().flatten().copied().collect();
    for (&id, b) in &bodies {
        if b.has_dyn {
            plan.writes.get_mut(&id).unwrap().extend(&all_writes);
        }
    }
    loop {
        let mut changed = false;
        for (&id, b) in &bodies {
            for callee in &b.callees {
                let more: Vec<_> = plan.writes[callee].difference(&plan.writes[&id]).copied().collect();
                changed |= !more.is_empty();
                plan.writes.get_mut(&id).unwrap().extend(more);
            }
        }
        if !changed { break; }
    }
    let reaches = |from: u32, to: u32| {
        let (mut seen, mut todo) = (BTreeSet::new(), vec![from]);
        while let Some(f) = todo.pop() {
            for &c in &bodies[&f].callees {
                if c == to {
                    return true;
                }
                if seen.insert(c) {
                    todo.push(c);
                }
            }
        }
        false
    };
    let cyclic: BTreeSet<u32> = bodies
        .keys()
        .copied()
        .filter(|&id| {
            bodies.len() > 60
                || bodies[&id].has_dyn
                || (any_dyn && !plan.owner.contains_key(&id))
                || reaches(id, id)
        })
        .collect();
    plan.cyclic = cyclic;
    plan.cyclic.extend(num_cyclic);
    plan.batch_need = compute_batch_need(&bodies, &all, &plan.cyclic);
    let roots: Vec<u32> = bodies
        .keys()
        .copied()
        .filter(|&id| {
            let fa = all[id as usize].as_ref().unwrap();
            // Its indirect calls bring no targets into the graph, so it would usually leave there.
            fa.has_loops && fa.counted_loops.is_empty() && !(bodies[&id].has_dyn && bodies[&id].callees.is_empty())
        })
        .collect();
    let root_set: BTreeSet<u32> = roots.iter().copied().collect();
    let (mut live_init, mut todo_init) = (BTreeSet::new(), roots.clone());
    while let Some(f) = todo_init.pop() { if live_init.insert(f) { todo_init.extend(&bodies[&f].callees); } }
    plan.use_ctx = !any_dyn && live_init.len() <= 32 && live_init.iter().all(|f| bodies[f].news == 0);
    if plan.use_ctx {
        let called: BTreeSet<u32> = live_init.iter().flat_map(|id| bodies[id].callees.iter().copied()).collect();
        let top_cls: BTreeSet<usize> = roots.iter().filter(|id| !called.contains(id)).filter_map(|id| plan.owner.get(id).copied()).filter(|&c| plan.fixed(c)).collect();
        if top_cls.len() == 1 {
            plan.root_cls = top_cls.into_iter().next();
        }
    }
    let mut converged = false;
    for _ in 0..4 {
        let mut next_ret = BTreeMap::new();
        for (&id, b) in &bodies {
            if let Some(rf) = b.ret_fact {
                next_ret.insert(id, rf);
            }
        }
        let mut arg_acc: BTreeMap<u32, Vec<Option<u32>>> = BTreeMap::new();
        for b in bodies.values() {
            for (callee, a) in &b.call_args {
                let fa_c = all[*callee as usize].as_ref().unwrap();
                if (root_set.contains(callee) && (any_dyn || plan.is_var_abi(*callee, fa_c)))
                    || (any_dyn && !plan.owner.contains_key(callee))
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
                            single_fixed_or_null(&plan.classes, u).then_some(u)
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
        if next_ret == plan.ret_facts && next_param == plan.param_facts {
            converged = true;
            break;
        }
        plan.ret_facts = next_ret;
        plan.param_facts = next_param;
        // The facts can show that a call finds no method and always throws. Go on without them then.
        let Some(next) = all_ids(&plan.owner, &plan.plain, &plan.closures)
            .into_iter()
            .map(|id| Some((id, plan.body(all[id as usize].as_ref().unwrap(), None)?)))
            .collect()
        else {
            break;
        };
        bodies = next;
    }
    if !converged {
        plan.ret_facts.clear();
        plan.param_facts.clear();
    }
    bodies = all_ids(&plan.owner, &plan.plain, &plan.closures)
        .into_iter()
        .map(|id| (id, plan.body(all[id as usize].as_ref().unwrap(), None).expect("typed in the last pass")))
        .collect();
    let roots: Vec<u32> = num.keys().copied().filter(|&id| all[id as usize].as_ref().unwrap().has_loops).chain(roots).collect();
    bodies.extend(num);
    if roots.is_empty() {
        return Graph::default();
    }
    // Text and cost of the copies of each function that can leave the tier.
    let copies: BTreeMap<u32, (String, usize)> = bodies
        .iter()
        .filter(|(_, b)| !b.exits.is_empty())
        .map(|(&id, b)| {
            let mut text = copy(id, Start::Exits(b.exits.clone()));
            let mut cost = text.len();
            if b.num.is_some() {
                return (id, (loop_back(&text, prefix, id), cost));
            }
            let headers = crate::emit::loop_headers(all[id as usize].as_ref().unwrap());
            if !headers.is_empty() {
                let loops = copy(id, Start::Headers(headers));
                cost += loops.len() * 17 / 10;
                text += &loops;
            }
            (id, (text, cost))
        })
        .collect();
    let (roots, live) = affordable(&bodies, &copies, roots, 30_000 + ordinary() / 2);
    let cert = infer_cert(view, &all, &plan, &bodies, &roots);
    let cbodies: Option<BTreeMap<u32, Body>> = cert.as_ref().and_then(|cp| {
        let body = |&id: &u32| Some((id, plan.body(all[id as usize].as_ref().unwrap(), Some(cp)).filter(|b| !b.unproven)?));
        cp.tree.iter().map(body).collect()
    });
    emit(prefix, &copies, view, &all, &plan, &bodies, roots, live, cert.as_ref().zip(cbodies.as_ref()), &sites)
}

/// The roots whose call trees fit into `left` bytes of C. Measured with Clang: next to a byte of
/// ordinary C, a byte of the tier takes up to 1.5 times as long to compile, and a byte of a loop
/// that starts in the middle up to 2.5 times. An empty module takes as long as 60,000 bytes.
fn affordable(bodies: &BTreeMap<u32, Body>, copies: &BTreeMap<u32, (String, usize)>, roots: Vec<u32>, mut left: usize) -> (Vec<u32>, BTreeSet<u32>) {
    // Each predicted cell target is already an edge in Body::callees.
    // Other live functions remain available to the checked
    // dispatch. Calls outside this set leave at the original call PC.
    // With numbers in registers, only a root has a second copy.
    let twice: BTreeSet<u32> = roots.iter().copied().collect();
    let cost_of = |f: &u32| if bodies[f].num.is_some() && !twice.contains(f) { 1 } else { 2 } * bodies[f].code.len() + copies.get(f).map_or(0, |c| c.1);
    // Put call chains before independent loops. Stable ordering keeps
    // equally connected roots in module order.
    let mut roots = roots;
    roots.sort_by_key(|id| std::cmp::Reverse((bodies[id].callees.len(), bodies[id].has_dyn)));
    let mut live = BTreeSet::new();
    let roots = roots
        .into_iter()
        .filter(|&id| {
            let (mut new, mut todo, mut cost) = (BTreeSet::new(), vec![id], 0);
            while let Some(f) = todo.pop() {
                if live.contains(&f) || !new.insert(f) {
                    continue;
                }
                todo.extend(&bodies[&f].callees);
                // Each body is emitted twice, for small integers and for every value.
                cost += cost_of(&f);
                if cost > left {
                    return false;
                }
            }
            left -= cost;
            live.append(&mut new);
            true
        })
        .collect();
    (roots, live)
}
