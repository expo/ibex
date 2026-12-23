//! @ref LLP 0037.000.000#3 — hoist locations from the live VM across a
//! receiver-preserving call. The SSA origin chooses a speculative hoist.
//! Identity, current header and a successfully bound slot authorize it.
use super::*;
use crate::pgo_feedback::IcFeedbackKind as Kind;
use crate::program::flow::Origin;

pub(super) struct Layout {
    pub owner: Option<usize>,
    pub root: u32,
    pub scale: u64,
    pub checked_this: bool,
    pub level: Level,
    pub facts: small::Facts,
    pub available: Option<usize>,
    pub proven: Option<usize>,
    pub length_result: Option<u8>,
    pub views: bool,
    pub fixed: Vec<(usize, u32)>,
    pub loans: bool,
    pub roles: Vec<roles::Source>,
    pub lengths: Vec<(usize, usize, usize, bool)>,
    pub extents: Vec<(usize, u32, u8, u16)>,
    pub verify: bool,
    pub slots: Vec<(usize, u32, u8)>,
    pub fields: Vec<pinned::Field>,
    pub methods: Vec<Method>,
    pub alternate_sites: Vec<(usize, u32, u8)>,
    pub rows: Vec<rows::Field>,
    pub numeric: usize,
    pub stable: invariant::Plan,
    pub shared: bool,
    pub demand: bool,
    pub siblings: bool,
}

pub(super) struct Method {
    pub role: usize,
    pub function: u32,
    pub atom: u16,
    pub ic: u8,
    pub target: Option<u32>,
    pub hot: bool,
}

pub(super) fn member(role: usize) -> String {
    if role == 0 {
        "layout".into()
    } else {
        format!("(layout+{role})")
    }
}

impl Layout {
    pub fn new(level: Level, verify: bool, root: u32) -> Self {
        let mode = std::env::var("IBEX_AOT_IBEX4_BINDINGS")
            .ok()
            .filter(|_| level >= Level::Scalars);
        let siblings = mode.as_deref() == Some("siblings");
        Self {
            owner: Some(0),
            root,
            scale: 1,
            checked_this: true,
            level,
            facts: small::Facts::default(),
            available: None,
            proven: None,
            length_result: None,
            views: false,
            fixed: vec![],
            loans: false,
            roles: vec![],
            lengths: vec![],
            extents: vec![],
            verify,
            slots: vec![],
            methods: vec![],
            alternate_sites: vec![],
            rows: vec![],
            numeric: 0,
            stable: invariant::Plan::default(),
            siblings,
            demand: cfg!(feature = "linked-regions")
                && level >= Level::Owners
                && std::env::var("IBEX_AOT_IBEX4_METHOD_GUARDS").as_deref() == Ok("demand"),
            shared: siblings || mode.as_deref() == Some("shared"),
            fields: vec![],
        }
    }

    // @ref LLP 0037.000.000#3 — a VM shortcut can count the call
    // while skipping every instruction in the child. Estimate the
    // relative traffic within that activation for guard placement only.
    pub fn enter(&mut self, profile: Option<&PgoFeedback>, target: u32, hits: u64) -> u64 {
        let Some(profile) = profile.filter(|_| self.level >= Level::Frequent) else {
            return hits;
        };
        let calls = self.traffic(hits);
        let sample = profile
            .values
            .range((target, 0)..=(target, u32::MAX))
            .map(|(_, v)| v.hits)
            .chain(
                profile
                    .mono_calls
                    .range((target, 0)..=(target, u32::MAX))
                    .map(|(_, v)| v.1),
            )
            .max()
            .unwrap_or(0);
        self.scale = calls.checked_div(sample).unwrap_or(1).max(1);
        calls
    }

    pub fn traffic(&self, hits: u64) -> u64 {
        hits.saturating_mul(self.scale)
    }

    pub fn bind_method(
        &mut self,
        parent: &Flow<'_>,
        site: &CallSite,
        target: u32,
        hot: bool,
    ) -> Option<usize> {
        if self.owner.is_none()
            || self.methods.len() >= 32
            || !crate::emit::loop_fast::distinct_sites(parent.body())
        {
            return None;
        }
        let (atom, ic) = site.lookup?;
        Some(self.method(Method {
            atom,
            role: self.owner?,
            function: parent.body().fn_id,
            ic,
            target: Some(target),
            hot,
        }))
    }

    fn method(&mut self, method: Method) -> usize {
        if self.shared
            && let Some(index) = self.methods.iter().position(|other| {
                other.role == method.role
                    && other.atom == method.atom
                    && other.target == method.target
                    && other.hot == method.hot
            })
        {
            // @ref LLP 0037.000#263 — the first occurrence of a shared
            // method can be on an untaken branch. Retain distinct sites
            // as alternative evidence for the very same target.
            let first = &self.methods[index];
            let site = (index, method.function, method.ic);
            if method.target.is_some()
                && (first.function, first.ic) != (method.function, method.ic)
                && self.alternate_sites.len() < 32
                && !self.alternate_sites.contains(&site)
            {
                self.alternate_sites.push(site);
            }
            return index;
        }
        self.methods.push(method);
        self.methods.len() - 1
    }

    pub fn declaration(&self, prefix: &str, length: Option<&str>) -> String {
        let m = self.methods.len().max(1);
        let n = self.slots.len().max(1);
        let count = 1 + self.roles.len();
        let mut out = format!(
            r#"    Ib4Slot offsets[{n}]={{0}};
    Ib4Method targets[{m}]={{0}};
    Ib4Layout data[{count}]={{0}};
    const Ib4Layout *layout=data;
    ib4_init(vm,data,tv,offsets,targets,{count}u);
"#
        );
        if self.numeric > 0 {
            writeln!(
                out,
                "    Ib4NumericParam numeric[{}]={{0}}; data->numeric=numeric;",
                self.numeric
            )
            .unwrap();
        }
        if self.level >= Level::Dense {
            out.push_str("    Ib4Dense dense={0}; data->dense=&dense;\n");
        }
        if self.level >= Level::Borrows && self.loans {
            out.push_str("    Ib4Loan loans[IBEX_BYTE_SLOTS+1]={{0}}; data->loans=loans;\n");
        }
        for (idx, r) in self.roles.iter().enumerate() {
            let base = member(r.base);
            writeln!(
                out,
                "    ib4_derive(vm,data+{}, {base},{}u,{}u);",
                idx + 1,
                r.function,
                r.site
            )
            .unwrap();
        }
        for (idx, &(role, f, k)) in self.slots.iter().enumerate() {
            let base = member(role);
            writeln!(
                out,
                "    offsets[{idx}]=ib4_bind_field(vm,{base},{f}u,{k}u);"
            )
            .unwrap();
        }
        for (
            idx,
            &Method {
                role,
                function: f,
                ic: k,
                target,
                ..
            },
        ) in self.methods.iter().enumerate()
        {
            let base = member(role);
            let callee = target.map_or_else(
                || "0u,NULL".to_owned(),
                |id| format!("{id}u,{prefix}_fn_{id}"),
            );
            writeln!(
                out,
                "    ib4_bind_method(vm,{base},{f}u,{k}u,{callee},targets+{idx});"
            )
            .unwrap();
            for &(slot, function, ic) in &self.alternate_sites {
                if slot == idx {
                    writeln!(out, "    if (!targets[{idx}].closure) ib4_bind_method(vm,{base},{function}u,{ic}u,{callee},targets+{idx});").unwrap();
                }
            }
        }
        self.declare_rows(&mut out);
        if !self.extents.is_empty() {
            writeln!(
                out,
                "    int32_t extents[{}]; data->extents=extents;",
                self.extents.len()
            )
            .unwrap();
            for (idx, &(role, func, ic, atom)) in self.extents.iter().enumerate() {
                writeln!(
                    out,
                    "    extents[{idx}]=ib4_extent(vm,data[{role}].owner,{func}u,{ic}u,{atom}u);"
                )
                .unwrap();
            }
        }
        if self.views {
            out.push_str("    ib4_borrow(vm,data);\n");
        }
        if self.level >= Level::Filter {
            writeln!(
                out,
                "    uint32_t buckets[32]={{0}}; ib4_index_watch(data,{}u,buckets);",
                self.methods.len()
            )
            .unwrap();
        } else if self.level >= Level::Derived {
            writeln!(out, "    ib4_watch(data,{}u);", self.methods.len()).unwrap();
        }
        self.protect_rows(&mut out);
        if let Some(name) = length {
            for role in self.lengths.iter().map(|l| l.0).collect::<BTreeSet<_>>() {
                writeln!(out, "    {name}_bind(vm,data+{role});").unwrap();
            }
        }
        out
    }

    pub fn predicts_this(&self, flow: &Flow<'_>, i: usize, reg: u8) -> bool {
        let f = flow.body();
        if self.owner.is_none() {
            return false;
        }
        let Some(value) = flow.step(i).input(reg) else {
            return false;
        };
        match value.origin {
            Origin::Operation(pc) => matches!(f.insts[f.pc_to_idx[&pc]].op, Op::LoadThis(_)),
            Origin::Parameter(_) => f
                .insts
                .iter()
                .any(|x| matches!(x.op,Op::LoadThis(r) if r==reg)),
        }
    }

    pub fn access(&mut self, ctx: &EmitCtx<'_>, flow: &Flow<'_>, i: usize) -> Option<String> {
        let f = flow.body();
        let (obj, ic, reg, write, atom) = match f.insts[i].op {
            Op::GetById { obj, ic, dst, atom } => (obj, ic, dst, false, atom),
            Op::PutById { obj, ic, val, atom } => (obj, ic, val, true, atom),
            _ => return None,
        };
        // @ref LLP 0037.000#137 — a proposed slot still needs a
        // matching shape and an actual location in this receiver. Without
        // observations keep every check at use and pin writable aliases.
        if !crate::emit::loop_fast::distinct_sites(f)
            || !ctx.feedback.map_or(self.level >= Level::Pinned, |p| {
                matches!(
                    p.ic_kind(f.fn_id, ic),
                    Some(Kind::MonoOwnInline | Kind::MonoOwnOverflow)
                )
            })
        {
            return None;
        }
        let role = self.predict(ctx, flow, i, obj)?;
        let base = member(role);
        let key = (role, f.fn_id, ic);
        let slot = if let Some(old) = self.slots.iter().position(|&x| x == key) {
            old
        } else {
            if self.slots.len() >= 96 {
                return None;
            }
            let values = ctx
                .feedback
                .and_then(|p| p.values.get(&(f.fn_id, f.insts[i].pc as u32)));
            let hot = self.level >= Level::Guarded
                && values.is_some_and(|p| self.traffic(p.hits) >= 10_000);
            let field = pinned::Field {
                role,
                atom,
                write,
                hot,
                integer: if write {
                    values.is_some_and(|v| v.second == crate::pgo_feedback::ValueFeedback::SMI)
                } else {
                    self.facts.load
                },
            };
            // Keep read and write permissions separate, even for one key.
            if self.shared
                && let Some(alias) = self.fields.iter().position(|other| {
                    other.role == role
                        && other.atom == atom
                        && other.write == write
                        && other.hot == hot
                        && other.integer == field.integer
                })
            {
                alias
            } else {
                self.fields.push(field);
                self.slots.push(key);
                self.slots.len() - 1
            }
        };
        let prechecked = self.fields[slot].hot;
        let check_slot = if prechecked && self.known_receiver(flow, i, obj, role) {
            String::new()
        } else {
            let present = if prechecked { "" } else { " || !place.storage" };
            format!("if(v{obj}!={base}->owner{present}) MISS; ")
        };
        let writable = if write && !prechecked {
            format!(
                "if ((uint32_t){base}->header & (FLAG_FROZEN | FLAG_IMMUTABLE_PROTO | FLAG_NON_EXTENSIBLE)) MISS; "
            )
        } else {
            String::new()
        };
        let shadow = (self.level >= Level::Pinned).then(|| self.group(slot));
        let typed_op = self.value_op(ctx, flow, i, true, shadow);
        let typed = typed_op.is_some();
        let operation = if !write && self.level >= Level::Guarded && !self.facts.load {
            format!("v{reg}=layout->full[{}];", shadow?)
        } else if let Some(typed) = typed_op {
            typed
        } else if write {
            format!("if (!aot_store_slot(vm,c,place.storage,place.offset,v{reg})) MISS;")
        } else if let Some(k) = shadow {
            format!("v{reg}=unpack_sv(c,layout->raw[{k}]);")
        } else {
            format!("v{reg}=unpack_sv(c,rd_u32(c+place.storage+place.offset));")
        };
        let check = if self.verify {
            format!("if(!ib4_matches(c,v{obj},{base},place)) __builtin_trap(); ")
        } else {
            String::new()
        };
        // @ref LLP 0037.000#137 — a derived base may be a view or
        // have an inherited field. Only rely on the snapshot when both
        // the live receiver and the own data location match.
        if !write && ctx.feedback.is_none() {
            return Some(format!(
                "{{ Ib4Slot place=layout->slots[{slot}]; if(v{obj}=={base}->owner && place.storage) {{ {check}{operation} }} else {{ if(!ib4_read(vm,v{obj},{atom},ics+{ic},&tmp)) MISS; v{reg}=tmp; }} }}"
            ));
        }
        let mut sync = self.sync(shadow, write, typed, reg);
        let mut operation = operation;
        if self.level >= Level::Scalars && self.fields[slot].integer {
            let k = shadow?;
            let name = self.integer_key(k);
            if write {
                let value = if self.facts.inputs.contains(reg) {
                    format!("n{reg}")
                } else {
                    "(int32_t)rd_u32(c+place.storage+place.offset)>>3".into()
                };
                sync = format!("if ({name}) {{ layout->numbers[{k}]={value}; }} else {{ {sync} }}");
            } else {
                operation = format!(
                    "if ({name}) {{ n{reg}=layout->numbers[{k}]; v{reg}=ib4_box_i(n{reg}); }} else {{ {operation} }}"
                );
                if self.verify {
                    sync = format!(
                        "if ({name}) {{ if(v{reg}!=unpack_sv(c,rd_u32(c+place.storage+place.offset))) __builtin_trap(); }} else {{ {sync} }}"
                    );
                }
            }
        }
        Some(format!(
            "{{ Ib4Slot place=layout->slots[{slot}]; {check_slot}{check}{writable}{operation} {sync} }}"
        ))
    }
}

impl Layout {
    /// @ref LLP 0037.000#138 — split a method read from the call.
    /// The data slot gives an object, not evidence for its call target.
    pub fn inherited(&mut self, ctx: &EmitCtx<'_>, flow: &Flow<'_>, i: usize) -> Option<String> {
        use crate::pgo_feedback::ValueFeedback as V;
        let f = flow.body();
        let inst = &f.insts[i];
        let Op::GetById { obj, atom, dst, ic } = inst.op else {
            return None;
        };
        if self.methods.len() >= 32 || !crate::emit::loop_fast::distinct_sites(f) {
            return None;
        }
        let (ambiguous, hot) = if let Some(feedback) = ctx.feedback {
            let values = feedback.values.get(&(f.fn_id, inst.pc as u32))?;
            let kind = feedback.ic_kind(f.fn_id, ic)?;
            let ambiguous = self.level >= Level::Overflow && kind == Kind::NonObjOrOther;
            if values.result != V::OBJECT
                || values.first != V::PLAIN
                || (!ambiguous && kind != Kind::MonoProtoInline)
            {
                return None;
            }
            (ambiguous, !ambiguous && self.traffic(values.hits) >= 10_000)
        } else {
            // @ref LLP 0037.000#138 — a read reaching a call target can
            // try the guarded method cache. Keep the normal read on miss.
            if !((i + 1)..f.insts.len()).take(8).any(|j| {
                CallSite::at(&f.insts[j]).is_some_and(|site| {
                    site.target == Some(dst) && flow.producer(j, dst) == Some(i)
                })
            }) {
                return None;
            }
            (true, false)
        };
        let role = self.predict(ctx, flow, i, obj)?;
        let k = self.method(Method {
            role,
            function: f.fn_id,
            ic,
            atom,
            target: None,
            hot,
        });
        let audit = if self.verify {
            format!(
                "uint64_t again; if(!ib4_read(vm,v{obj},{atom},ics+{ic},&again)) MISS; if(again!=tmp) __builtin_trap();"
            )
        } else {
            String::new()
        };
        // @ref LLP 0037.000.000#3 — mixed profile kinds include
        // inherited overflow slots. Bind on a positive live match only.
        // An unrecognized entry keeps the ordinary read and recovery.
        if ambiguous {
            let base = member(role);
            let original = format!("ib4_read(vm,v{obj},{atom},ics+{ic},&tmp)");
            return Some(format!(
                "{{ if(v{obj}=={base}->owner && layout->methods[{k}].closure) {{ tmp=PTAG_OBJECT|layout->methods[{k}].closure; {audit} }} else if(!{original}) MISS; v{dst}=tmp; }}"
            ));
        }
        let read = self.method_read(flow, i, obj, k, "tmp");
        Some(format!("{{ {read} {audit} v{dst}=tmp; }}"))
    }
}
