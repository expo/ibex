//! @ref LLP 0037.000#103 — lower reachable typed blocks. Every noncommitting
//! return unwinds to the same root header. A successful backedge is the only
//! instruction that publishes a new set of root live registers.
use super::reserve::Guard;
use super::{FuncAnalysis, Op, compile::*};
use Kind::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

struct Block<'a> {
    regs: Registers,
    function: u32,
    receiver: Kind,
    text: String,
    children: BTreeSet<u32>,
    bound: Guard,
    stores: u32,
    defs: &'a mut BTreeSet<(String, &'static str)>,
}
impl Block<'_> {
    fn read(&self, r: u8) -> Step<Kind> {
        self.regs.get(&r).copied().ok_or_else(|| {
            Stop::Invalid(format!(
                "missing definition of r{r} in fn#{}",
                self.function
            ))
        })
    }
    fn numeric(&self, r: u8) -> Step<String> {
        let k = self.read(r)?;
        require(k.number())?;
        Ok(k.name(r))
    }
    fn set(&mut self, r: u8, k: Kind, value: String) {
        self.regs.insert(r, k);
        if k.scalar() || k == Record {
            let name = k.name(r);
            self.defs.insert((name.clone(), k.c()));
            if !value.is_empty() {
                self.text += &format!("{name}={value};");
            }
        }
    }
    // @ref LLP 0037.000#188 — private arithmetic is signed 32-bit.
    // Check the narrower slot at PutById before updating its value.
    fn checked(&mut self, dst: u8, op: &str, a: &str, b: &str) {
        self.set(dst, I, String::new());
        self.text += &format!("TRY(!__builtin_{op}_overflow({a},{b},&i{dst}));");
    }
    fn input(&mut self, dst: u8, (n, k): (usize, Kind)) {
        if matches!(k, View(..)) {
            self.text += &format!("TRY(s->a{n}.p);");
        }
        self.set(dst, k, format!("s->a{n}"));
    }
    fn call(
        &mut self,
        p: &mut Program<'_>,
        dst: u8,
        callee: Kind,
        this: Kind,
        args: &[u8],
    ) -> Step<()> {
        let mut actual = vec![];
        let mut tags = vec![];
        for &r in args {
            let k = self.read(r)?;
            require(k.number() || (k == Record && matches!(callee, Closure(_))))?;
            actual.push(k.name(r));
            tags.push(k);
        }
        match callee {
            Pow(_) if args.len() == 2 => {
                let (x, exponent) = (&actual[0], &actual[1]);
                self.text += &format!("TRY({exponent}==2);");
                self.set(dst, D, format!("(double){x}*(double){x}"));
            }
            Math(n) if args.len() == 1 => {
                let a = &actual[0];
                self.set(
                    dst,
                    D,
                    format!("s->a{n}?fabs((double){a}):floor((double){a})"),
                );
            }
            Closure(child) if matches!(this, U | Owner) => {
                let t = p.child(child, tags, this)?;
                self.children.insert(child);
                self.set(dst, t, String::new());
                actual.insert(0, "s".into());
                if t.scalar() {
                    actual.push(format!("&{}", t.name(dst)));
                }
                self.text += &format!("{}TRY(run{child}({}));", p.guards.tick(), actual.join(","));
            }
            _ => return Err(Stop::Miss),
        }
        Ok(())
    }
    fn index(&mut self, obj: u8, key: u8) -> Step<(usize, u8, String)> {
        let View(n, t) = self.read(obj)? else {
            return Err(Stop::Miss);
        };
        require(self.read(key)? == I)?;
        let k = I.name(key);
        self.text += &self.bound.check(&format!("(uint32_t){k}<s->a{n}.n"));
        Ok((n, t, k))
    }
    fn op(&mut self, p: &mut Program<'_>, op: Op) -> Step<()> {
        let f = self.function;
        use Op::*;
        if p.policy < super::Policy::Indexes && matches!(op, IncDec { .. } | Gt { .. }) {
            return Err(Stop::Miss);
        }
        match op {
            Mov { dst, src } => {
                let k = self.read(src)?;
                self.set(dst, k, k.name(src));
            }
            LoadUndef(r) => self.set(r, U, String::new()),
            LoadZero(r) => self.set(r, I, "0".into()),
            LoadConstF64 { dst, idx } if p.policy >= super::Policy::Buffers => {
                let v = p.view.const_f64(idx).ok_or(Stop::Miss)?;
                require(v.is_finite())?;
                self.set(dst, D, format!("u64_to_f64(UINT64_C({}))", v.to_bits()));
            }
            LoadI8 { dst, imm } => self.set(dst, I, imm.to_string()),
            LoadI32 { dst, imm }
                if p.policy >= super::Policy::Indexes
                    && (-0x10000000..0x10000000).contains(&imm) =>
            {
                self.set(dst, I, imm.to_string())
            }
            LoadThis(r) => {
                require(self.receiver == Owner)?;
                p.uses_receiver = true;
                self.set(r, Owner, String::new());
            }
            RequireObject { src } => require(self.read(src)? == Owner)?,
            GetUpval { dst, idx } => self.input(dst, p.capture(f, idx)?),
            GetUpvals { dst, start, count } => {
                for j in 0..count {
                    self.input(dst + j, p.capture(f, start + j)?);
                }
            }
            GetGlobalById { dst, atom, ic } => self.set(dst, p.global(f, ic, atom)?, String::new()),
            GetById { dst, obj, ic, .. } if self.read(obj)? == Record => {
                self.set(dst, D, String::new());
                let pics = if p.families.contains_key(&f) {
                    format!("s->pic{f}")
                } else {
                    format!("s->vm->funcs[{f}].ics")
                };
                let args = format!("s->vm,s->receiver,o{obj},{pics}+{ic},&d{dst}");
                // A generated load always uses the same verified callback
                // and property, even if the caller swaps its arguments.
                if let Some(site @ 0..8) = p.record_reads {
                    p.record_reads = Some(site + 1);
                    let check = u8::from(p.guards == Guard::Checked);
                    self.text += &format!("TRY(turn_read({args},&s->read{site},{check}));");
                } else {
                    self.text += &format!("TRY(turn_field({args}));");
                }
            }
            GetById { dst, obj, atom, ic } => {
                self.input(dst, p.field(f, ic, atom, self.read(obj)?, false)?)
            }
            PutById { obj, val, atom, ic } => {
                require(self.read(val)? == I)?;
                let (n, _) = p.field(f, ic, atom, self.read(obj)?, true)?;
                if p.policy >= super::Policy::Signed {
                    self.text += &format!("TRY(SMALL(i{val}));");
                }
                self.text += &format!("s->a{n}=i{val};");
            }
            GetLength { dst, obj } => {
                let value = match self.read(obj)? {
                    Array(n) => format!("s->a{n}.len"),
                    View(n, _) => format!("s->a{n}.n"),
                    _ => return Err(Stop::Miss),
                };
                self.set(dst, I, value);
            }
            GetByVal { dst, obj, key } => {
                if let Array(n) = self.read(obj)? {
                    require(self.read(key)? == I)?;
                    self.set(dst, Record, String::new());
                    self.text += &format!("TRY(turn_array_load(&s->a{n},i{key},&o{dst}));");
                    return Ok(());
                }
                let (n, t, k) = self.index(obj, key)?;
                if t == 8 {
                    self.set(dst, D, String::new());
                    self.text += &format!("memcpy(&d{dst},s->a{n}.p+8u*{k},8);");
                    // Keep the raw double private. Publishing a value
                    // canonicalizes NaN. A raw store still declines NaN.
                    if p.policy < super::Policy::Doubles {
                        self.text += &format!("TRY(!isnan(d{dst}));");
                    }
                } else {
                    self.set(dst, I, format!("(int32_t)word(s->a{n}.p+4u*{k})"));
                    if p.policy >= super::Policy::Signed {
                        if t == 6 {
                            self.text += &format!("TRY(i{dst}>=0);");
                        }
                        return Ok(());
                    }
                    self.text += &if t == 6 {
                        format!("TRY((uint32_t)i{dst}<0x10000000u);")
                    } else {
                        format!("TRY(SMALL(i{dst}));")
                    };
                }
            }
            PutByVal { obj, key, val } => {
                self.stores = 1;
                if let Array(n) = self.read(obj)? {
                    require(self.read(key)? == I && self.read(val)? == Record)?;
                    self.text += &format!(
                        "TRY(turn_array_write(s->vm,&s->a{n},i{key},o{val}));TRY(store(s,s->a{n}.slots+4u*i{key},o{val}));"
                    );
                    return Ok(());
                }
                let (n, t, k) = self.index(obj, key)?;
                if t == 8 && p.policy >= super::Policy::Buffers {
                    self.stores = 2;
                    // Log both words in native order. A miss on the
                    // second store unwinds the first with the same log.
                    let x = self.numeric(val)?;
                    self.text += &format!("{{double value=(double){x};TRY(!isnan(value));uint32_t words[2];memcpy(words,&value,8);
uint8_t*dest=s->a{n}.p+8u*{k};TRY(store(s,dest,words[0]));TRY(store(s,dest+4,words[1]));}}");
                    return Ok(());
                }
                require(t != 8 && self.read(val)? == I)?;
                self.text += &format!("TRY(store(s,s->a{n}.p+4u*{k},(uint32_t)i{val}));");
            }
            Call { dst, base, argc } => {
                require(argc <= 8)?;
                let args = (0..argc).map(|i| base + 2 + i).collect::<Vec<_>>();
                self.call(p, dst, self.read(base)?, self.read(base + 1)?, &args)?;
            }
            Call0 { dst, callee } => self.call(p, dst, self.read(callee)?, U, &[])?,
            Call1 { dst, callee, a0 } => self.call(p, dst, self.read(callee)?, U, &[a0])?,
            Call2 {
                dst,
                callee,
                a0,
                a1,
            } => self.call(p, dst, self.read(callee)?, U, &[a0, a1])?,
            CallThis1 {
                dst,
                callee,
                this_r,
                a0,
            } => self.call(p, dst, self.read(callee)?, self.read(this_r)?, &[a0])?,
            CallThis2 {
                dst,
                callee,
                this_r,
                a0,
                a1,
            } => self.call(p, dst, self.read(callee)?, self.read(this_r)?, &[a0, a1])?,
            CallProp1 {
                dst,
                obj,
                a0,
                atom,
                ic,
            } => {
                let this = self.read(obj)?;
                let (_, callee) = p.field(f, ic, atom, this, false)?;
                self.call(p, dst, callee, this, &[a0])?;
            }
            CallProp2 {
                dst,
                obj,
                a0,
                a1,
                atom,
                ic,
            } => {
                let this = self.read(obj)?;
                let (_, callee) = p.field(f, ic, atom, this, false)?;
                self.call(p, dst, callee, this, &[a0, a1])?;
            }
            IncDec {
                dst,
                old: src,
                delta: 0,
            } => {
                self.set(dst, self.read(src)?, self.numeric(src)?);
            }
            IncDec {
                dst,
                old: src,
                delta: imm,
            }
            | AddI8N { dst, src, imm } => {
                let t = self.read(src)?;
                if t == I && p.policy >= super::Policy::Signed && self.bound == Guard::Local {
                    self.checked(dst, "add", &I.name(src), &imm.to_string());
                    return Ok(());
                }
                self.set(dst, t, format!("{}+({imm})", self.numeric(src)?));
                if t == I {
                    self.text += &self.bound.check(&format!("SMALL(i{dst})"));
                }
            }
            Add { dst, a, b }
            | AddN { dst, a, b }
            | Sub { dst, a, b }
            | SubN { dst, a, b }
            | Mul { dst, a, b }
            | MulN { dst, a, b }
            | Div { dst, a, b }
            | DivN { dst, a, b }
            | Lt { dst, a, b }
            | Le { dst, a, b }
            | Gt { dst, a, b }
            | Ge { dst, a, b }
            | Mod { dst, a, b } => {
                let left = self.numeric(a)?;
                let right = self.numeric(b)?;
                let this = self.read(a)?;
                let that = self.read(b)?;
                let symbol = match op {
                    Add { .. } | AddN { .. } => "+",
                    Sub { .. } | SubN { .. } => "-",
                    Mul { .. } | MulN { .. } => "*",
                    Div { .. } | DivN { .. } => "/",
                    Lt { .. } => "<",
                    Le { .. } => "<=",
                    Gt { .. } => ">",
                    Ge { .. } => ">=",
                    _ => "%",
                };
                let expr = format!("{left}{symbol}{right}");
                match symbol {
                    "<" | "<=" | ">" | ">=" => self.set(dst, B, expr),
                    "/" => self.set(dst, D, format!("(double){expr}")),
                    "%" => {
                        require(that == I)?;
                        if this == D {
                            self.text += &format!("TRY(ASINT({left}));");
                        }
                        self.text += &format!("TRY({left}>=0&&{right}>0);");
                        self.set(dst, I, format!("(int32_t){expr}"));
                    }
                    "*" if this == I && that == I && self.bound != Guard::Local => {
                        self.text += &self.bound.check(&format!(
                            "{left}>=0&&{right}>=0&&(int64_t){expr}<0x10000000"
                        ));
                        self.set(dst, I, expr);
                    }
                    _ if this == I && that == I && p.policy >= super::Policy::Signed => {
                        let builtin = match symbol {
                            "*" => {
                                self.text += &format!("TRY({left}>=0&&{right}>=0);");
                                "mul"
                            }
                            "+" => "add",
                            "-" => "sub",
                            _ => return Err(Stop::Miss),
                        };
                        self.checked(dst, builtin, &left, &right);
                    }
                    _ if this == I && that == I => {
                        if symbol == "*" {
                            self.text +=
                                &format!("TRY({left}>=0&&{right}>=0&&(int64_t){expr}<0x10000000);");
                        }
                        self.set(dst, I, expr);
                        if symbol != "*" {
                            self.text += &format!("TRY(SMALL(i{dst}));");
                        }
                    }
                    _ => self.set(dst, D, expr),
                }
            }
            _ => return Err(Stop::Miss),
        }
        Ok(())
    }
    fn branch(&mut self, op: Op, policy: super::Policy) -> Step<(String, usize)> {
        use Op::*;
        Ok(match op {
            Jmp { target } | Jmp32 { target } => (String::new(), target),
            IncAndJLessN { ra, rb, target } if policy >= super::Policy::Counted => {
                // @ref LLP 0037.000#186 — read both operands first. Leave aliased
                // operands to the VM. The increment stays private until edge
                // commits a backedge or publishes the fallthrough state.
                require(ra != rb && self.read(ra)? == I)?;
                let bound = self.numeric(rb)?;
                if policy >= super::Policy::Signed {
                    self.checked(ra, "add", &I.name(ra), "1");
                } else {
                    self.text += &format!("++i{ra};TRY(SMALL(i{ra}));");
                }
                (format!("i{ra}<{bound}"), target)
            }
            JTrue { cond, target } | JFalse { cond, target } => {
                require(self.read(cond)? == B)?;
                (
                    format!(
                        "{}i{cond}",
                        if matches!(op, JTrue { .. }) { "" } else { "!" }
                    ),
                    target,
                )
            }
            JLess { a, b, target }
            | JLessN { a, b, target }
            | JStrictEq { a, b, target }
            | JStrictNeq { a, b, target } => {
                let cmp = match op {
                    JStrictEq { .. } => "==",
                    JStrictNeq { .. } => "!=",
                    _ => "<",
                };
                (
                    format!("{}{cmp}{}", self.numeric(a)?, self.numeric(b)?),
                    target,
                )
            }
            JStrictEqI8 { a, imm, target } | JStrictNeqI8 { a, imm, target } => {
                let cmp = if matches!(op, JStrictEqI8 { .. }) {
                    "=="
                } else {
                    "!="
                };
                (format!("{}{cmp}{imm}", self.numeric(a)?), target)
            }
            _ => return Err(Stop::Miss),
        })
    }
}

// @ref LLP 0037.000.000#4 — leave an entirely successful final iteration
// at the actual forward successor. Build the complete recipe first. No
// operation after the first frame write may fail, call out or roll back.
fn leave(
    fa: &FuncAnalysis,
    next: usize,
    initial: &Registers,
    regs: &Registers,
    passive: crate::analyze::RegSet,
) -> Option<String> {
    let mut out = String::new();
    for r in fa.live_in[next].difference(passive).iter() {
        let kind = *regs.get(&r)?;
        let value = match kind {
            I | D => format!("f64_to_u64((double){})", kind.name(r)),
            B => format!("i{r}?ETAG_TRUE:ETAG_FALSE"),
            Record => format!("PTAG_OBJECT|o{r}"),
            U => "ETAG_UNDEFINED".to_string(),
            Owner => "s->receiver".to_string(),
            _ if initial.get(&r) == Some(&kind) => continue,
            _ => return None,
        };
        out += &format!("s->regs[{r}]={value};");
    }
    Some(out)
}

pub(super) fn walk(
    p: &mut Program<'_>,
    fa: &FuncAnalysis,
    start: usize,
    end: usize,
    initial: Registers,
    this: Kind,
) -> Step<Body> {
    build(p, fa, start, end, initial, this, None)
}

// @ref LLP 0037.000#187 — first discover blocks with a path to a checked commit. Rebuild from
// the original inputs so speculative dependencies of dead arms do not
// guard entry. Edges to those arms still perform ordinary recovery.
fn build(
    p: &mut Program<'_>,
    fa: &FuncAnalysis,
    start: usize,
    end: usize,
    initial: Registers,
    this: Kind,
    keep: Option<&BTreeSet<usize>>,
) -> Step<Body> {
    let f = fa.fn_id;
    let outer = f == p.root;
    let checkpoint =
        (outer && p.policy >= super::Policy::Paths && keep.is_none()).then(|| p.clone());
    let mut parents: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut commits = Vec::new();
    let mut args = vec![];
    let mut params = vec!["State*s".to_string()];
    let mut defs = BTreeSet::new();
    let mut init = String::new();
    let mut publish = String::new();
    for (&r, &k) in &initial {
        let name = k.name(r);
        if outer {
            if k.number() || k == Record {
                defs.insert((name.clone(), k.c()));
                publish += &format!("s->a{}={name};", p.live(r));
                init += &format!("{name}=s->a{};\n", p.live(r));
            }
        } else {
            args.push(k);
            params.push(format!("{} {name}", k.c()));
        }
    }
    let mut exits = BTreeSet::new();
    let allow_exit = outer && p.exits.is_some();
    let mut active = crate::analyze::RegSet::EMPTY;
    for &r in initial.keys() {
        active.insert(r);
    }
    let passive = fa.live_in[start].difference(active);
    let mut segment = super::reserve::Segment::default();
    let mut bounds = super::ranges::Ranges::new(p.guards);
    let mut queue = VecDeque::from([(start, initial.clone())]);
    let mut seen = BTreeMap::new();
    let mut blocks = BTreeMap::new();
    let mut result = None;
    let mut cost = 0;
    let (mut regs, mut frames) = (0, 0);
    while let Some((index, mut incoming)) = queue.pop_front() {
        incoming.retain(|r, _| fa.live_in[index].contains(*r));
        let pc = fa.insts[index].pc;
        if keep.is_some_and(|live| !live.contains(&index)) {
            blocks.insert(pc, "return 0;".to_owned());
            continue;
        }
        if let Some(old) = seen.insert(pc, incoming.clone()) {
            if old != incoming {
                return Err(Stop::Invalid(format!(
                    "incompatible live values in fn#{f} at {pc}"
                )));
            }
            continue;
        }
        p.inst_count += 1;
        if p.inst_count > 2048 {
            return Err(Stop::Invalid("turn too large".into()));
        }
        let inst = &fa.insts[index];
        let op = inst.op;
        let mut text = String::new();
        let bound = bounds.begin(fa, index, &incoming, &mut text);
        let mut block = Block {
            regs: incoming,
            function: f,
            receiver: this,
            text,
            bound,
            stores: 0,
            defs: &mut defs,
            children: BTreeSet::new(),
        };
        let guards = p.guards;
        let tick = guards.tick();
        let mut edge = |b: &mut Block<'_>, target: usize| -> Step<()> {
            let &next = fa
                .pc_to_idx
                .get(&target)
                .ok_or_else(|| Stop::Invalid("invalid target".into()))?;
            if allow_exit
                && next > end
                && let Some(writes) = leave(fa, next, &initial, &b.regs, passive)
            {
                commits.push(index);
                exits.insert(target);
                b.text += &format!("{writes}return {};", target + 2);
                return Ok(());
            }
            if next < start || next > end {
                b.text += "return 0;";
                return Ok(());
            }
            if target <= pc {
                if guards != Guard::Local {
                    segment.backedge(target);
                }
                b.text += tick;
            }
            if outer && next == start {
                for (&r, &t) in &initial {
                    if b.read(r)? != t {
                        return Err(Stop::Invalid(format!("unstable r{r} at turn backedge")));
                    }
                }
                commits.push(index);
                b.text += &publish;
                b.text += "return 1;";
                result = Some(U);
            } else {
                if checkpoint.is_some() {
                    parents.entry(next).or_default().push(index);
                }
                queue.push_back((next, b.regs.clone()));
                b.text += &format!("goto L{target};");
            }
            Ok(())
        };
        let outcome = match op {
            Op::Ret(_) | Op::RetUndef if !outer => {
                let t = if let Op::Ret(r) = op {
                    let kind = block.read(r)?;
                    if !kind.scalar() {
                        return Err(Stop::Invalid("unsupported child return".into()));
                    }
                    block.text += &format!("*out={};", kind.name(r));
                    kind
                } else {
                    U
                };
                if result.replace(t).is_some_and(|old| old != t) {
                    return Err(Stop::Invalid("mixed turn results".into()));
                }
                block.text += "return 1;";
                Ok(())
            }
            _ if op.jump_target().is_some() => {
                block.branch(op, p.policy).and_then(|(cond, target)| {
                    if cond.is_empty() {
                        edge(&mut block, target)
                    } else {
                        block.text += &format!("if({cond}){{");
                        edge(&mut block, target)?;
                        block.text += "}";
                        edge(&mut block, pc + inst.len)
                    }
                })
            }
            _ => block
                .op(p, op)
                .and_then(|()| edge(&mut block, pc + inst.len)),
        };
        if let Err(stop) = outcome {
            match stop {
                Stop::Miss => block.text = "return 0;".into(),
                e => return Err(e),
            }
        }
        segment.write(block.stores);
        for child in block.children {
            let b = &p.bodies[&child];
            if p.guards != Guard::Local {
                segment.call(pc + inst.len, b.reservation)?;
            }
            cost += b.cost;
            regs = regs.max(b.regs);
            frames = frames.max(b.frames);
        }
        blocks.insert(pc, block.text);
    }
    let result = result.ok_or(Stop::Miss)?;
    if let Some(saved) = checkpoint {
        let mut live = BTreeSet::new();
        while let Some(i) = commits.pop() {
            if live.insert(i)
                && let Some(preds) = parents.remove(&i)
            {
                commits.extend(preds);
            }
        }
        if live.len() < seen.len() {
            *p = saved;
            return build(p, fa, start, end, initial, this, Some(&live));
        }
    }
    if allow_exit {
        p.exits = Some(exits);
    }
    if result.scalar() {
        params.push(format!("{} *out", result.c()));
    }
    let mut code = format!("INLINE int run{f}({}){{\n", params.join(","));
    for (name, ty) in defs {
        if !params.contains(&format!("{ty} {name}")) {
            code += &format!("{ty} {name};\n");
        }
    }
    code += &init;
    cost += blocks.len();
    let (reservation, guard) = segment.plan(p.guards, fa.insts[start].pc, outer);
    for (pc, body) in blocks {
        let pre = if segment.header(pc) {
            guard.as_str()
        } else {
            ""
        };
        code += &format!("L{pc}: {pre}{body}\n");
    }
    code += "}\n";
    Ok(Body {
        args,
        this,
        result,
        code,
        regs: regs + fa.meta.num_regs as usize,
        frames: frames + 1,
        cost,
        reservation,
    })
}
