//! @ref LLP 0037.000#175 — a pure comparison can borrow a group of
//! locations across calls and read fresh numbers at their original PCs.
use super::*;
use crate::analyze::op_normal_succs;
use crate::pgo_feedback::{IcFeedbackKind as Ic, ValueFeedback as V};
use std::collections::BTreeMap;

pub(super) fn mode() -> Option<bool> {
    match std::env::var("IBEX_AOT_IBEX4_FIELDS").as_deref() {
        Ok("numbers") => Some(false),
        Ok("check-numbers") => Some(true),
        _ => None,
    }
}

pub(super) fn lower(
    flow: &Flow<'_>,
    pgo: &PgoFeedback,
    site: &CallSite,
    layout: &mut layout::Layout,
    root: bool,
) -> Option<String> {
    use Op::*;
    let verify = mode()? || layout.stable.policy == invariant::Policy::Check;
    let argc = site.args.len();
    let fixed = if root {
        layout.stable.args(site)
    } else {
        RegSet::EMPTY
    };
    let slots = &mut layout.numeric;
    let id = layout.root;
    let f = flow.body();
    let len = f.insts.len();
    if !(5..=64).contains(&len) || f.has_loops || !crate::emit::loop_fast::distinct_sites(f) {
        return None;
    }
    let mut fields = BTreeMap::<u8, Vec<u8>>::new();
    let mut states = vec![None; len];
    states[0] = Some((RegSet::EMPTY, RegSet::EMPTY));
    let mut body = String::new();
    let mut returns = false;
    for (i, inst) in f.insts.iter().enumerate() {
        let Some((mut numbers, mut flags)) = states[i] else {
            continue;
        };
        checked(flow, i, Phase::Before)?;
        let pc = inst.pc;
        if f.label_pcs.contains(&pc) {
            writeln!(body, "field_{pc}: ;").unwrap();
        }
        match inst.op {
            GetById { dst, obj, ic, atom }
                if usize::from(obj) < argc && usize::from(dst) >= argc =>
            {
                let v = pgo.values.get(&(f.fn_id, pc as u32))?;
                if !matches!(
                    pgo.ic_kind(f.fn_id, ic),
                    Some(Ic::MonoOwnInline | Ic::DiOwnInline | Ic::PolyOwnInline)
                ) || v.first != V::PLAIN
                    || v.result == 0
                    || v.result & !(V::SMI | V::NUMBER) != 0
                {
                    return None;
                }
                let group = fields.entry(obj).or_default();
                let index = group.len();
                if index >= 8 {
                    return None;
                }
                group.push(ic);
                if fixed.contains(obj) {
                    write!(
                        body,
                        "    if(ib4_hold_{id}) d{dst}=arg{obj}->values[{index}]; else "
                    )
                    .unwrap();
                }
                writeln!(body,"    if(!ib4_numeric_field(c,v{obj},group{obj}->slot[{index}],&d{dst})) goto general_fields;").unwrap();
                if verify {
                    writeln!(body,"    if(ibex_aot_compact_get_by_id(vm,c,v{obj},{atom},ics+{ic},&tmp)!=1 || f64_to_u64(d{dst})!=tmp) __builtin_trap();").unwrap();
                }
                flags.remove(dst);
                numbers.insert(dst);
            }
            Lt { dst, a, b } | Le { dst, a, b } | Gt { dst, a, b } | Ge { dst, a, b }
                if usize::from(dst) >= argc && numbers.contains(a) && numbers.contains(b) =>
            {
                let sign = match inst.op {
                    Lt { .. } => "<",
                    Le { .. } => "<=",
                    Gt { .. } => ">",
                    _ => ">=",
                };
                writeln!(body, "    b{dst}=d{a}{sign}d{b};").unwrap();
                numbers.remove(dst);
                flags.insert(dst);
            }
            JTrue { cond, target } | JFalse { cond, target }
                if target > pc && flags.contains(cond) =>
            {
                let inv = if matches!(inst.op, JFalse { .. }) {
                    "!"
                } else {
                    ""
                };
                writeln!(body, "    if({inv}b{cond}) goto field_{target};").unwrap();
            }
            Ret(r) if flags.contains(r) => {
                writeln!(body, "    *out=b{r}?ETAG_TRUE:ETAG_FALSE; return 1;").unwrap();
                returns = true;
            }
            _ => return None,
        }
        for j in op_normal_succs(inst.op, i, len, &f.pc_to_idx)
            .into_iter()
            .flatten()
        {
            if j <= i || j >= len {
                return None;
            }
            states[j] = Some(match states[j] {
                None => (numbers, flags),
                Some((a, b)) => (numbers.intersect(a), flags.intersect(b)),
            });
        }
    }
    if !returns
        || fields.is_empty()
        || fields.values().any(|sites| sites.len() < 2)
        || *slots + fields.len() > 8
    {
        return None;
    }
    let mut out = String::from("    {\n");
    for i in argc..usize::from(f.meta.num_regs) {
        writeln!(out, "    double d{i}; int b{i};").unwrap();
    }
    for (reg, sites) in fields {
        let n = sites.len();
        let list = sites
            .iter()
            .map(|ic| ic.to_string())
            .collect::<Vec<_>>()
            .join(",");
        if fixed.contains(reg) {
            layout.stable.projected = true;
            writeln!(
                out,
                "    static const uint8_t fields{reg}[]={{{list}}};
    const Ib4NumericLayout *group{reg}=NULL;
    Ib4NumericParam *arg{reg}=layout->numeric+{slots};
    if(ib4_hold_{id}) {{
        if(!ib4_hold_values(arg{reg},c,v{reg},ics,fields{reg},{n})) goto general_fields;
    }} else {{
        group{reg}=ib4_numeric_shape(arg{reg},c,v{reg},ics,fields{reg},{n});
        if(!group{reg}) goto general_fields;
    }}"
            )
            .unwrap();
            *slots += 1;
            continue;
        }
        writeln!(out,"    static const uint8_t fields{reg}[]={{{list}}};
    const Ib4NumericLayout *group{reg}=ib4_numeric_shape(layout->numeric+{slots},c,v{reg},ics,fields{reg},{n});
    if(!group{reg}) goto general_fields;").unwrap();
        *slots += 1;
    }
    out.push_str(&body);
    out.push_str("    }\ngeneral_fields: ;\n");
    Some(out)
}
