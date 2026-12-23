//! Construct the guarded inputs in dependency order. One owner, no arbitrary
//! effect within a completed turn. The only call outs are checked intrinsics.
//! @ref LLP 0037.000#103 — profile hints are always revalidated.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub(super) enum Kind {
    I,
    D,
    B,
    U,
    Owner,
    View(usize, u8),
    Closure(u32),
    Global(usize),
    Math(usize),
    Pow(usize),
    Array(usize),
    Record,
}
impl Kind {
    pub fn number(self) -> bool {
        matches!(self, Self::D | Self::I)
    }
    pub fn scalar(self) -> bool {
        self.number() || self == Self::B
    }
    pub fn c(self) -> &'static str {
        match self {
            Self::D => "double",
            Self::Record => "uint32_t",
            _ => "int32_t",
        }
    }
    pub fn name(self, r: u8) -> String {
        format!(
            "{}{r}",
            match self {
                Self::D => 'd',
                Self::Record => 'o',
                _ => 'i',
            }
        )
    }
}

#[derive(Clone, Copy, Eq, PartialEq, Debug, Ord, PartialOrd)]
enum Source {
    Live(u8),
    Capture(u32, u8),
    Global(u16),
    Method(usize, u16),
    Field(u16),
}
#[derive(Clone, Copy)]
struct Input {
    source: Source,
    kind: Kind,
    via: (u32, u8),
    store: Option<(u32, u8)>,
}
pub(super) type Registers = BTreeMap<u8, Kind>;

#[derive(Debug)]
pub(super) enum Stop {
    Miss,
    Invalid(String),
}
pub(super) type Step<T> = std::result::Result<T, Stop>;
pub(super) fn require(t: bool) -> Step<()> {
    if t { Ok(()) } else { Err(Stop::Miss) }
}

#[derive(Clone, Debug)]
pub(super) struct Body {
    pub args: Vec<Kind>,
    pub this: Kind,
    pub result: Kind,
    pub code: String,
    pub regs: usize,
    pub frames: usize,
    pub cost: usize,
    pub reservation: Option<super::reserve::Cost>,
}
#[derive(Clone)]
pub(super) struct Program<'a> {
    pub view: &'a ModuleView<'a>,
    pub root: u32,
    hints: Samples,
    inputs: Vec<Input>,
    lookup: BTreeMap<Source, usize>,
    pub stack: Vec<u32>,
    pub bodies: BTreeMap<u32, Body>,
    pub families: BTreeMap<u32, Vec<u32>>,
    pub order: Vec<u32>,
    pub inst_count: usize,
    pub uses_receiver: bool,
    pub policy: Policy,
    pub guards: super::reserve::Guard,
    pub record_reads: Option<usize>,
    pub exits: Option<BTreeSet<usize>>,
}

impl Program<'_> {
    fn bind(&mut self, source: Source, via: (u32, u8), hint: Option<Hint>) -> Step<(usize, Kind)> {
        if let Some(&n) = self.lookup.get(&source) {
            return Ok((n, self.inputs[n].kind));
        }
        let n = self.inputs.len();
        if n >= 128 {
            return Err(Stop::Invalid("too many turn inputs".into()));
        }
        let kind = match source {
            Source::Global(_) => Kind::Global(n),
            Source::Method(..) => Kind::Math(n),
            _ => match hint.ok_or(Stop::Miss)? {
                Hint::Array if self.policy >= Policy::Records => Kind::Array(n),
                Hint::Record if self.policy >= Policy::Records => Kind::Record,
                Hint::Receiver => Kind::Owner,
                Hint::Undefined
                    if self.policy >= Policy::Buffers && matches!(source, Source::Live(_)) =>
                {
                    Kind::U
                }
                Hint::Undefined => return Err(Stop::Miss),
                Hint::Pow if self.policy >= Policy::Branches => Kind::Pow(n),
                Hint::Pow | Hint::Array | Hint::Record => return Err(Stop::Miss),
                Hint::Integer => Kind::I,
                Hint::Double => Kind::D,
                Hint::View(k) => Kind::View(n, k),
                Hint::Closure(id) => {
                    require(id < self.view.header.num_functions)?;
                    Kind::Closure(id)
                }
            },
        };
        self.lookup.insert(source, n);
        self.inputs.push(Input {
            source,
            kind,
            via,
            store: None,
        });
        Ok((n, kind))
    }
    pub fn capture(&mut self, id: u32, idx: u8) -> Step<(usize, Kind)> {
        // @ref LLP 0037.000#103 — only an inlined call establishes the
        // closure instance. A live sibling may share the root's function ID.
        require(id != self.root)?;
        self.bind(
            Source::Capture(id, idx),
            (id, idx),
            self.hints.get(&(id, UV, idx.into())).copied(),
        )
    }
    pub fn global(&mut self, id: u32, ic: u8, key: u16) -> Step<Kind> {
        Ok(self.bind(Source::Global(key), (id, ic), None)?.1)
    }
    pub fn field(
        &mut self,
        id: u32,
        ic: u8,
        key: u16,
        receiver: Kind,
        write: bool,
    ) -> Step<(usize, Kind)> {
        let s = match receiver {
            Kind::Owner => Source::Field(key),
            Kind::Global(g) if !write => Source::Method(g, key),
            _ => return Err(Stop::Miss),
        };
        let (n, t) = self.bind(s, (id, ic), self.hints.get(&(id, IC, ic.into())).copied())?;
        if write {
            require(t == Kind::I)?;
            self.inputs[n].store = Some((id, ic));
        }
        Ok((n, t))
    }
    pub fn child(&mut self, id: u32, args: Vec<Kind>, this: Kind) -> Step<Kind> {
        if let Some(b) = self.bodies.get(&id) {
            require(args == b.args && this == b.this)?;
            return Ok(b.result);
        }
        require(!self.stack.contains(&id) && self.stack.len() < 4 && self.bodies.len() < 16)?;
        let m = self.view.function_meta(id).ok_or(Stop::Miss)?;
        require(m.code_len <= 512 && args.len() == m.num_params as usize)?;
        let child = analyze(self.view, id).map_err(|_| Stop::Miss)?;
        if this == Kind::U
            && args.contains(&Kind::Record)
            && self.policy >= Policy::Families
            && let Some(ids) = family::members(self.view, &child)
        {
            self.families.insert(id, ids);
        }
        let sig = args
            .iter()
            .enumerate()
            .map(|(r, &t)| (r as u8, t))
            .collect();
        self.stack.push(id);
        let body = machine::walk(self, &child, 0, child.insts.len() - 1, sig, this).map_err(
            |e| match e {
                Stop::Miss => Stop::Invalid(format!("no supported return in fn#{id}")),
                e => e,
            },
        )?;
        self.stack.pop();
        let result = body.result;
        self.order.push(id);
        self.bodies.insert(id, body);
        Ok(result)
    }
}

pub fn lower(
    view: &ModuleView<'_>,
    fa: &FuncAnalysis,
    start: usize,
    end: usize,
    hints: Samples,
) -> Result<String> {
    lower_as(view, fa, start, end, hints, None, Policy::Jumps).map(|(code, _)| code)
}

// Each checked region owns a register struct, an undo log and typed
// callees. A function can have a different signature at another site.
pub(super) fn lower_as(
    view: &ModuleView<'_>,
    fa: &FuncAnalysis,
    start: usize,
    end: usize,
    hints: Samples,
    namespace: Option<&str>,
    policy: Policy,
) -> Result<(String, BTreeSet<usize>)> {
    let root = fa.fn_id;
    let indexes = policy >= Policy::Indexes;
    let mut p = Program {
        view,
        root,
        hints,
        inputs: vec![],
        lookup: BTreeMap::new(),
        stack: vec![root],
        bodies: BTreeMap::new(),
        families: BTreeMap::new(),
        order: vec![],
        inst_count: 0,
        uses_receiver: !indexes,
        policy,
        guards: super::reserve::Guard::configured(policy),
        record_reads: matches!(
            std::env::var("IBEX_AOT_IBEX4_RECORDS").as_deref(),
            Ok("value")
        )
        .then_some(0),
        exits: (policy >= Policy::Finish).then(BTreeSet::new),
    };
    let mut sig = Registers::new();
    // A register completely untouched between this header and its
    // backedge is already in the correct slot for every exit.
    let mut live = fa.live_in[start];
    if indexes {
        let mut needed = crate::analyze::RegSet::EMPTY;
        for inst in &fa.insts[start..=end] {
            let (reads, writes) = crate::analyze::op_use_def(inst.op, fa.meta.num_regs);
            needed.union_with(reads);
            needed.union_with(writes);
        }
        live = live.intersect(needed);
    }
    for r in live.iter() {
        let hint = p.hints.get(&(root, REG, r.into())).copied();
        let (_, kind) = p
            .bind(Source::Live(r), (root, 0), hint)
            .map_err(|_| format!("missing or unsupported hint for r{r}"))?;
        sig.insert(r, kind);
    }
    let body = machine::walk(&mut p, fa, start, end, sig, Kind::Owner).map_err(|e| match e {
        Stop::Miss => "loop lacks a complete checked backedge".to_string(),
        Stop::Invalid(reason) => reason,
    })?;
    p.order.push(root);
    p.bodies.insert(root, body);
    let code = p.finish()?;
    let Some(name) = namespace else {
        return Ok((code, BTreeSet::new()));
    };
    let mut definitions = String::new();
    let mut end = String::new();
    for local in ["State", "store", "turn"]
        .into_iter()
        .map(str::to_owned)
        .chain(p.order.iter().map(|id| format!("run{id}")))
    {
        definitions += &format!("#define {local} {name}_{local}\n");
        end += &format!("#undef {local}\n");
    }
    Ok((
        format!("{definitions}{code}\n{end}"),
        p.exits.unwrap_or_default(),
    ))
}

impl Program<'_> {
    pub fn live(&self, r: u8) -> usize {
        self.lookup[&Source::Live(r)]
    }
    fn finish(&self) -> Result<String> {
        let root = self.root;
        let body = &self.bodies[&root];
        let store_check = self.guards.check("s->count<LOG_CAP");
        if body.cost > 4096 {
            return Err("excessive inlined turn cost".into());
        }
        let depth = body.frames;
        let regs = body.regs;
        let mut fields = String::new();
        let mut guards = String::new();
        let mut save = String::new();
        let mut rollback = String::new();
        let mut publish = String::new();
        let mut commit = String::new();
        let mut closures = BTreeMap::new();
        let mut stores = BTreeSet::new();
        let mut slots = BTreeSet::new();
        if self.uses_receiver
            || self.inputs.iter().any(|i| {
                matches!(i.kind, Kind::Owner)
                    || matches!(i.source, Source::Field(_) | Source::Global(_))
            })
        {
            guards += "PRE(obj(fp->this_val) && (uint32_t)fp->this_val!=vm->global_obj);\n";
            guards += "uint8_t *o=c+(uint32_t)fp->this_val;\n";
            guards += "PRE((word(o)&(255u|FLAG_FROZEN|FLAG_IMMUTABLE_PROTO|FLAG_OBJ_NON_CONFIG|FLAG_NON_EXTENSIBLE))==CELL_OBJECT && word(o+4));\n";
        }
        // These fields live for one entry, including all of its completed
        // iterations. A miss discards them along with the private state.
        for site in 0..self.record_reads.unwrap_or_default() {
            fields += &format!("TurnRead read{site};\n");
            guards += &format!("s->read{site}=(TurnRead){{0}};\n");
        }
        for &id in self.families.keys() {
            fields += &format!("const Pic4 *pic{id};\n");
        }
        for &id in &self.order {
            guards += &format!("PRE(m[{id}].code && (!m[{id}].num_ics || m[{id}].ics));\n");
        }
        for (
            n,
            &Input {
                source,
                kind,
                via,
                store,
            },
        ) in self.inputs.iter().enumerate()
        {
            let (f, ic) = store.unwrap_or(via);
            let pic = format!("m[{f}].ics+{ic}");
            match source {
                Source::Live(r) => {
                    guards += &format!("uint64_t v{n}=r[{r}];\n");
                    if kind == Kind::Record {
                        publish += &format!("r[{r}]=PTAG_OBJECT|s->a{n};\n");
                    }
                    if kind.number() {
                        publish += &format!("r[{r}]=f64_to_u64((double)s->a{n});\n");
                    }
                }
                Source::Capture(child, i) => {
                    let base = closures
                        .get(&child)
                        .ok_or("turn closure lacks a live source")?;
                    guards += &format!(
                        "uint64_t v{n}=unpack_sv(c,word(c+(uint32_t)v{base}+OFF_CL_UPVALS+{i}*4));\n"
                    );
                }
                Source::Global(_) => {
                    guards += &format!(
                        "uint64_t v{n}; PRE(inline_pic_get_own_props(c,vm->global_obj,{pic},&v{n}) && obj(v{n}) && v{n}!=fp->this_val && c[(uint32_t)v{n}]==CELL_OBJECT && word(c+(uint32_t)v{n}+4));\n"
                    );
                }
                Source::Method(g, _) => {
                    guards += &format!(
                        "uint64_t v{n}; PRE(inline_pic_get_own_props(c,(uint32_t)v{g},{pic},&v{n}));\n"
                    );
                }
                Source::Field(_) => {
                    if matches!(kind, Kind::Closure(_)) {
                        guards += &format!(
                            "uint64_t v{n};PRE(inline_pic_get_obj(vm,c,fp->this_val,{pic},&v{n}));\n"
                        );
                    } else {
                        slots.insert(n);
                        guards += &format!("uint8_t *p{n}=slot(o,{pic});\n");
                        if matches!(kind, Kind::View(..)) {
                            guards +=
                                &format!("uint64_t v{n}=p{n}?unpack_sv(c,word(p{n})):SV_EMPTY;\n");
                        } else {
                            guards +=
                                &format!("PRE(p{n});uint64_t v{n}=unpack_sv(c,word(p{n}));\n");
                        }
                        if store.is_some() {
                            guards += &format!("PRE((word(p{n})&STAG_MASK)==STAG_SMI);\n");
                            stores.insert(n);
                            save += &format!("int32_t old{n}=s->a{n};\n");
                            rollback += &format!("s->a{n}=old{n};\n");
                            commit += &format!(
                                "uint32_t sv{n}=((uint32_t)s->a{n}<<3)|STAG_SMI;memcpy(p{n},&sv{n},4);\n"
                            );
                        }
                    }
                }
            }
            match kind {
                Kind::Closure(id) => {
                    if let Some(ids) = self.families.get(&id) {
                        let check = ids
                            .iter()
                            .map(|k| format!("target{n}=={k}u"))
                            .collect::<Vec<_>>()
                            .join("||");
                        guards += &format!(
                            "PRE(obj(v{n}) && c[(uint32_t)v{n}]==CELL_CLOSURE);uint32_t target{n}=word(c+(uint32_t)v{n}+4);PRE({check});PRE(clo(vm,v{n},target{n}) && m[target{n}].code && m[target{n}].ics);s->pic{id}=m[target{n}].ics;\n"
                        );
                    } else {
                        guards += &format!("PRE(clo(vm,v{n},{id}));\n");
                    }
                    if let Some(first) = closures.insert(id, n) {
                        guards += &format!("PRE(v{first}==v{n});\n");
                    }
                }
                Kind::View(_, k) => {
                    fields += &format!("View a{n};\n");
                    if matches!(source, Source::Field(_)) {
                        guards +=
                            &format!("if(!check_view(vm,v{n},{k},&s->a{n}))s->a{n}=(View){{0}};\n");
                    } else {
                        guards += &format!("PRE(check_view(vm,v{n},{k},&s->a{n}));\n");
                    }
                }
                Kind::I | Kind::D => {
                    fields += &format!("{} a{n};\n", kind.c());
                    guards += &format!("PRE(v{n}<FIRST_TAG_BITS);\n");
                    if kind == Kind::I {
                        guards += &format!("PRE(ASINT(u64_to_f64(v{n})));\n");
                    }
                    guards += &format!("s->a{n}=u64_to_f64(v{n});\n");
                }
                Kind::U => guards += &format!("PRE(v{n}==ETAG_UNDEFINED);\n"),
                Kind::Owner => guards += &format!("PRE(v{n}==fp->this_val);\n"),
                Kind::Math(_) => {
                    fields += &format!("int a{n};\n");
                    guards += &format!(
                        "s->a{n}=native(vm,v{n},BID_MATH_ABS); PRE(s->a{n}||native(vm,v{n},BID_MATH_FLOOR));\n"
                    );
                }
                Kind::Array(_) => {
                    fields += &format!("TurnArray a{n};\n");
                    guards += &format!("PRE(turn_array(vm,v{n},&s->a{n}));\n");
                }
                Kind::Record => {
                    fields += &format!("uint32_t a{n};\n");
                    guards += &format!(
                        "PRE(obj(v{n}) && !((uint32_t)v{n}&7u) && c[(uint32_t)v{n}]==CELL_OBJECT);s->a{n}=(uint32_t)v{n};\n"
                    );
                }
                Kind::Pow(_) => {
                    guards += &format!("PRE(native(vm,v{n},BID_MATH_POW));\n");
                }
                Kind::Global(_) => (),
                _ => return Err("unexpected turn input".into()),
            }
        }
        for n in &stores {
            for j in &slots {
                if n != j {
                    guards += &format!("PRE(p{n}!=p{j});\n");
                }
            }
        }
        let code = self
            .order
            .iter()
            .map(|id| self.bodies[id].code.as_str())
            .collect::<String>();
        let (ret, done) = if self.exits.as_ref().is_some_and(|exits| !exits.is_empty()) {
            (
                "uint64_t",
                format!(
                    "if(action>1){{COUNT(finishes);{commit}return ((uint64_t)(action-2)<<32)|s->left;}}"
                ),
            )
        } else {
            ("uint32_t", String::new())
        };
        Ok(format!(
            r#"
typedef struct {{
 {fields}
 VmState *vm; uint64_t receiver; uint64_t *regs;
 uint32_t left,count;
 Undo stack[LOG_CAP ? LOG_CAP : 1];
}} State;
INLINE int store(State*s,uint8_t *p,uint32_t v){{
 {store_check}
 s->stack[s->count++]=(Undo){{p,word(p)}};
 memcpy(p,&v,4);
 return 1;
}}
{code}
static {ret} turn(VmState *vm,CallFrame *fp,uint32_t budget){{
 COUNT(starts);
 PRE(!vm->gc_stress && budget>1 && vm->aot_depth+{depth}<IBEX_AOT_MAX_DEPTH);
 PRE(fp->num_regs==vm->funcs[OWNER].num_regs);
 PRE(vm->frames_end-fp>{depth} && vm->reg_stack_end-fp->regs>={regs});
 uint8_t *c=vm->cage_base;
 PRE(ibex_turn_matches(vm,ibex_ssa_ibc,IMAGE_LEN,OWNER));
 const FuncExecMeta *m=vm->funcs;
 uint64_t *r=fp->regs;
 State state,*s=&state;
 s->vm=vm;s->receiver=fp->this_val;s->regs=r;
 {guards}
 for(;;){{
  {save}
  s->left=budget;s->count=0;
  int action=run{root}(s);
  if(!action){{
   if(s->count)COUNT(undos);
   while(s->count){{Undo u=s->stack[--s->count];memcpy(u.ptr,&u.old,4);}}
   {rollback}
   break;
  }}
  {done}
  COUNT(turns);
  budget=s->left;
 }}
 {commit}
 {publish}
 return budget;
}}
"#
        ))
    }
}
