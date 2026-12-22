//! @ref LLP 0037.000#132 — test passing the actual resolved builtin
//! directly to a scalar operation, independently of loop admission.
use super::*;
use crate::pgo_feedback::ValueFeedback;

pub(crate) struct Sites<'a> {
    profile: Option<&'a PgoFeedback>,
    declared: bool,
    distinct: bool,
    collections: bool,
    slots: bool,
    primitives: bool,
    change: bool,
    text: bool,
}

impl Plan {
    pub fn sites<'a>(&self, ctx: &EmitCtx<'a>) -> Option<Sites<'a>> {
        let f = ctx.fa;
        let (slots, primitives, change) = match self.variant {
            Variant::Sites { slots } => (slots, false, false),
            Variant::Loop { level, .. } if level >= Level::Primitives => {
                (false, true, level >= Level::Change)
            }
            _ => return None,
        };
        let collections =
            change && std::env::var("IBEX_AOT_IBEX4_MAPS").as_deref() == Ok("collections");
        if !(self.trained || collections)
            || !f.needs_cage
            || f.start != Start::Entry
            || f.fn_id == ctx.view.header.entry_func
            || !ordinary(f.meta.flags)
        {
            return None;
        }
        Some(Sites {
            profile: ctx.feedback.filter(|_| self.trained),
            collections,
            declared: false,
            slots,
            primitives,
            text: change && std::env::var("IBEX_AOT_IBEX4_TEXT").as_deref() == Ok("all"),
            change,
            distinct: crate::emit::loop_fast::distinct_sites(f),
        })
    }
}

impl Sites<'_> {
    pub fn open(
        &mut self,
        out: &mut String,
        helpers: &mut String,
        ctx: &EmitCtx<'_>,
        i: usize,
    ) -> bool {
        let Some((dst, guard)) = self.probe(ctx, i) else {
            return false;
        };
        if !self.declared {
            helpers.push_str(include_str!("sites.c"));
            if self.text {
                helpers.push_str(include_str!("text.c"));
            }
            if self.change {
                helpers.push_str(include_str!("change.c"));
            }
            if self.collections {
                map_methods(helpers);
                helpers.push_str(include_str!("collections.c"));
            }
            if self.slots {
                helpers.push_str(include_str!("values.c"));
                helpers.push_str(include_str!("slots.c"));
            }
            self.declared = true;
        }
        writeln!(
            out,
            "    {{ uint64_t _sval __attribute__((unused)), _scv __attribute__((unused)); if (__builtin_expect(({guard}),1)) {{"
        )
        .unwrap();
        if let Some(dst) = dst {
            writeln!(out, "        r{dst}=_sval;").unwrap();
        }
        ctx.reset_after_region(out);
        out.push_str("    } else {\n");
        true
    }

    fn probe(&self, ctx: &EmitCtx<'_>, i: usize) -> Option<(Option<u8>, String)> {
        let f = ctx.fa;
        let inst = &f.insts[i];
        let obs = |pc: usize| {
            self.profile?
                .values
                .get(&(f.fn_id, pc as u32))
                .filter(|v| v.hits >= 10_000)
        };
        if self.slots
            && let Some(hints) = obs(inst.pc)
            && let Some(hit) = self.access(ctx, inst, hints)
        {
            return Some(hit);
        }
        if !self.primitives
            && let Op::GetById { dst, obj, ic, .. } = inst.op
        {
            let v = obs(inst.pc)?;
            if self.distinct
                && v.first == ValueFeedback::STRING
                && v.result == ValueFeedback::OBJECT
            {
                return Some((
                    Some(dst),
                    format!(
                        "(r{obj}&PTAG_MASK)==PTAG_STRING && inline_pic_get_proto_synth(vm,cage,SYNTH_SHAPE_STRING,ics+{ic},&_sval)"
                    ),
                ));
            }
            return None;
        }
        let site = CallSite::at(inst)?;
        // A lookup consumed by the interpreter's own inline cache may
        // have no value sample. Only use the name to select the guard.
        if self.collections
            && self.distinct
            && let Some((atom, ic)) = site.lookup
        {
            let obj = site.receiver?;
            let name = ctx.view.string_to_rust(atom.into());
            match (name.as_deref(), site.args.as_slice()) {
                (Some("get" | "has"), [key]) => {
                    return Some((
                        Some(site.dst),
                        format!("ib4_lookup(vm,cage,ics[{ic}].entries,r{obj},r{key},&_sval)"),
                    ));
                }
                (Some("set"), [key, value]) => {
                    let dispatch = if super::direct_builtins() {
                        "ibex_try_call_coll_fast"
                    } else {
                        "ibex_try_call_native_fast"
                    };
                    return Some((
                        Some(site.dst),
                        format!(
                            "!vm->gc_stress && fp+1<vm->frames_end && vm->aot_depth<IBEX_AOT_MAX_DEPTH &&
            cached_map_method(vm,cage,ics[{ic}].entries,r{obj})==BID_MAP_SET &&
            {dispatch}(vm,cage,BID_MAP_SET,r{obj},(uint64_t[]){{r{key},r{value}}},2u,&_sval)"
                        ),
                    ));
                }
                _ => {}
            }
        }
        let id = obs(inst.pc + inst.len - 1)?.native;
        let n = site.args.len();
        let change = self.change && changes_array(id, n);
        // @ref LLP 0037.000#181 — select bounded text operations by native ID and arity.
        let text = self.text && matches!((id, n), (60 | 61, 1) | (62..=67, 1..=2));
        if !text && !change && !primitive(id, n, self.primitives) {
            return None;
        }
        let recv = receiver(&site, "r");
        let target = if let Some(r) = site.target {
            format!("(_scv=r{r},1)")
        } else {
            if !self.distinct {
                return None;
            }
            let (atom, ic) = site.lookup?;
            // Preserve the pre-lookup suspension check even for a replaced fill.
            if ctx.view.string_to_rust(atom.into()).as_deref() == Some("fill") {
                return None;
            }
            let get = methods::family(id).unwrap_or("aot_profiled_method");
            format!("{get}(vm,cage,{recv},{atom},ics+{ic},&_scv)")
        };
        let values = args(&site, "r");
        let args = values.trim_start_matches(',');
        let guard = if text {
            let x = site.args[0];
            let y = site
                .args
                .get(1)
                .map_or_else(|| "ETAG_UNDEFINED".to_owned(), |r| format!("r{r}"));
            format!("{target} && ib4_resolved_text(vm,cage,_scv,{recv},{id}u,r{x},{y},&_sval)")
        } else if change {
            let arg = site
                .args
                .first()
                .map_or("ETAG_UNDEFINED".to_string(), |r| format!("r{r}"));
            format!(
                "!vm->gc_stress && fp+1<vm->frames_end && vm->aot_depth<IBEX_AOT_MAX_DEPTH && {target} && ib4_array_change(vm,cage,_scv,{recv},{id}u,{arg},&_sval)"
            )
        } else {
            format!(
                "{target} && ib4_builtin(vm,cage,_scv,{recv},{id}u,(uint64_t[]){{{args}}},{n}u,&_sval)"
            )
        };
        Some((Some(site.dst), guard))
    }
}

impl Sites<'_> {
    /// @ref LLP 0037.000#133 — check only at the actual operation. Reads
    /// can feed an arbitrary consumer, including an ordinary VM call.
    fn access(
        &self,
        ctx: &EmitCtx<'_>,
        inst: &Inst,
        v: &ValueFeedback,
    ) -> Option<(Option<u8>, String)> {
        use crate::pgo_feedback::IcFeedbackKind as Kind;
        use ValueFeedback as V;
        use values::singleton;
        let kind = v.result;
        let slot = |ic| match ctx.ic_kind(ic)? {
            Kind::MonoOwnInline => Some(0),
            Kind::MonoOwnOverflow => Some(1),
            _ => None,
        };
        Some(match inst.op {
            Op::GetById { obj, dst, ic, .. }
                if self.distinct && v.first == V::PLAIN && singleton(kind) =>
            {
                let overflow = slot(ic)?;
                (
                    Some(dst),
                    format!("ib4_get_slot(cage,r{obj},ics+{ic},{overflow},{kind}u,&_sval)"),
                )
            }
            Op::PutById { obj, val, ic, .. }
                if self.distinct && v.first == V::PLAIN && singleton(v.second) =>
            {
                let overflow = slot(ic)?;
                let kind = v.second;
                (
                    None,
                    format!("ib4_set_slot(vm,cage,r{obj},ics+{ic},{overflow},{kind}u,r{val})"),
                )
            }
            Op::GetByIdx { obj, dst, idx } if v.first == V::ARRAY && singleton(kind) => (
                Some(dst),
                format!("ib4_element(cage,r{obj},{idx}u,{kind}u,&_sval)"),
            ),
            Op::GetByVal { obj, dst, key }
                if v.first == V::ARRAY && v.second == V::SMI && singleton(kind) =>
            {
                (
                    Some(dst),
                    format!("ib4_element_key(cage,r{obj},r{key},{kind}u,&_sval)"),
                )
            }
            _ => return None,
        })
    }
}

pub(super) fn changes_array(id: u32, n: usize) -> bool {
    matches!((id, n), (33, 1) | (34, 0))
}
pub(super) fn primitive(id: u32, n: usize, extended: bool) -> bool {
    (extended && matches!((id, n), (72 | 81 | 82 | 83 | 211 | 213 | 222 | 453, 1)))
        || matches!(
            (id, n),
            (31 | 73 | 90 | 91 | 92 | 94 | 97, 1) | (95 | 96, 2..=4) | (98, 2) | (424..=431, 1)
        )
}
