//! Compile a length-prefixed string writer as a single guarded transaction.
//! @ref LLP 0037.000#78 — prove the taken path of each callee before writing any bytes.

use crate::PreparedModule;
use crate::analyze::{
    DecodedOp::{self, *},
    FuncAnalysis, Start,
};
use crate::pgo_feedback::PgoFeedback;
use crate::program::Predictions;
use ibex_bc::ModuleView;
use std::fmt::Write;

pub(crate) mod cursor;

// @ref LLP 0037.000#244 — choose a candidate at a verified bytecode
// site. The generated code must still resolve and check the live call.
fn predictions<'a>(
    m: &'a PreparedModule<'_>,
    profile: Option<&'a PgoFeedback>,
) -> Option<Predictions<'a>> {
    if let Some(p) = profile {
        return Some(Predictions::Observed(p));
    }
    let paths = m.paths.as_ref()?;
    (paths.static_loops && std::env::var("IBEX_AOT_IBEX4_CURSOR").as_deref() == Ok("static"))
        .then_some(Predictions::Static(&paths.graph))
}

// Values 0..arity name the original arguments. Each definition gets a fresh
// number, so matching two uses also proves no register clobber between them.
type Value = u16;

struct Path<'a> {
    f: &'a FuncAnalysis,
    next: usize,
    regs: [Value; 256],
    fresh: Value,
}

impl<'a> Path<'a> {
    fn new(f: &'a FuncAnalysis, arity: u16) -> Option<Self> {
        if f.start != Start::Entry
            || f.meta.num_params != arity
            || !f.handlers.is_empty()
            || f.meta.flags
                & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
                != 0
            || !crate::emit::loop_fast::distinct_sites(f)
        {
            return None;
        }
        let mut regs = [Value::MAX; 256];
        for r in 0..arity {
            regs[r as usize] = r;
        }
        Some(Self {
            f,
            next: 0,
            regs,
            fresh: arity,
        })
    }

    fn take(&mut self) -> Option<DecodedOp> {
        let op = self.f.insts.get(self.next)?.op;
        self.next += 1;
        Some(op)
    }

    fn get(&self, reg: u8) -> Value {
        self.regs[reg as usize]
    }

    fn set(&mut self, reg: u8) -> Value {
        let id = self.fresh;
        self.fresh += 1;
        self.regs[reg as usize] = id;
        id
    }

    fn forward(&mut self, target: usize) -> Option<()> {
        let idx = *self.f.pc_to_idx.get(&target)?;
        (idx >= self.next).then_some(())?;
        self.next = idx;
        Some(())
    }

    fn done(&mut self) -> Option<()> {
        match self.take()? {
            RetUndef => Some(()),
            Jmp { target } | Jmp32 { target } => {
                self.forward(target)?;
                matches!(self.take()?, RetUndef).then_some(())
            }
            _ => None,
        }
    }

    fn this(&mut self) -> Option<Value> {
        let LoadThis(dst) = self.take()? else {
            return None;
        };
        Some(self.set(dst))
    }

    fn captures<const N: usize>(&mut self) -> Option<(u8, [Value; N])> {
        let GetUpvals { dst, start, count } = self.take()? else {
            return None;
        };
        if usize::from(count) != N
            || usize::from(dst) + N > 256
            || usize::from(start) + N > usize::from(self.f.meta.num_upvalues)
        {
            return None;
        }
        Some((start, std::array::from_fn(|n| self.set(dst + n as u8))))
    }

    fn read(&mut self, object: Value) -> Option<(Value, u16, u8)> {
        let GetById { dst, obj, atom, ic } = self.take()? else {
            return None;
        };
        (self.get(obj) == object).then_some(())?;
        Some((self.set(dst), atom, ic))
    }

    fn store(&mut self, object: Value, field: u16, value: Value) -> Option<u8> {
        let PutById { obj, atom, ic, val } = self.take()? else {
            return None;
        };
        ((self.get(obj), atom, self.get(val)) == (object, field, value)).then_some(ic)
    }

    fn constant(&mut self) -> Option<(Value, u32)> {
        let (reg, n) = match self.take()? {
            LoadI8 { dst, imm } => (dst, u32::try_from(imm).ok()?),
            LoadI32 { dst, imm } => (dst, u32::try_from(imm).ok()?),
            LoadZero(dst) => (dst, 0),
            _ => return None,
        };
        Some((self.set(reg), n))
    }

    fn sum(&mut self, x: Value, y: Value) -> Option<Value> {
        let (Add { dst, a, b } | AddN { dst, a, b }) = self.take()? else {
            return None;
        };
        ((self.get(a), self.get(b)) == (x, y)).then_some(())?;
        Some(self.set(dst))
    }

    fn method(&mut self, object: Value, method: Value, arg: Value) -> Option<()> {
        let CallThis1 {
            dst,
            callee,
            this_r,
            a0,
        } = self.take()?
        else {
            return None;
        };
        ((self.get(this_r), self.get(callee), self.get(a0)) == (object, method, arg))
            .then_some(())?;
        self.set(dst);
        Some(())
    }

    fn call3(&mut self, args: [Value; 3]) -> Option<Value> {
        let Call3 {
            dst,
            callee,
            a0,
            a1,
            a2,
        } = self.take()?
        else {
            return None;
        };
        ([a0, a1, a2].map(|r| self.get(r)) == args).then_some(())?;
        let fun = self.get(callee);
        self.set(dst);
        Some(fun)
    }

    fn child<'m>(
        &self,
        module: &'m PreparedModule<'_>,
        targets: Predictions<'_>,
        arity: u16,
    ) -> Option<Path<'m>> {
        let call = &self.f.insts[self.next - 1];
        let id = targets.single(self.f, call)?;
        module.compiled_fns.contains(&id).then_some(())?;
        Path::new(module.analyses.get(id as usize)?.as_ref()?, arity)
    }
}

// Both loops start at zero, jump to the same latch reached by their
// ASCII arm, and charge exactly one taken backedge per code unit.
// The non-ASCII arm is unreachable under the generated string guard.
fn ascii_loop(view: &ModuleView<'_>, mut p: Path<'_>, copy: bool) -> Option<u8> {
    let GetLength { dst, obj: 0 } = p.take()? else {
        return None;
    };
    let len = p.set(dst);
    let cursor = match p.take()? {
        Mov { dst, src } if copy && p.get(src) == 2 => dst,
        LoadZero(dst) if !copy => dst,
        _ => return None,
    };
    let cur = p.set(cursor);
    let LoadZero(index) = p.take()? else {
        return None;
    };
    let i = p.set(index);
    let (Jmp { target: latch } | Jmp32 { target: latch }) = p.take()? else {
        return None;
    };
    let top = p.f.insts.get(p.next)?.pc;
    let (method, atom, ic) = p.read(0)?;
    if view.string_entry(atom.into())?.raw != b"charCodeAt"
        || view.string_entry(atom.into())?.is_two_byte
    {
        return None;
    }
    let Mov { dst, src } = p.take()? else {
        return None;
    };
    (p.get(src) == i).then_some(())?;
    let old = p.set(dst);
    let AddI8N { dst, src, imm: 1 } = p.take()? else {
        return None;
    };
    (p.get(src) == old && dst == index).then_some(())?;
    let next = p.set(dst);
    let CallThis1 {
        dst,
        callee,
        this_r,
        a0,
    } = p.take()?
    else {
        return None;
    };
    ((p.get(callee), p.get(this_r), p.get(a0)) == (method, 0, old)).then_some(())?;
    let ch = p.set(dst);
    let LoadConstF64 { dst, idx } = p.take()? else {
        return None;
    };
    (view.const_f64(idx)? == f64::from(0xffff_ff80u32)).then_some(())?;
    let mask = p.set(dst);
    let BitAnd { dst, a, b } = p.take()? else {
        return None;
    };
    ((p.get(a), p.get(b)) == (ch, mask)).then_some(())?;
    let masked = p.set(dst);
    let JStrictNeqI8 { a, imm: 0, .. } = p.take()? else {
        return None;
    };
    (p.get(a) == masked).then_some(())?;
    let advanced = if copy {
        let IncDec { dst, old, delta: 0 } = p.take()? else {
            return None;
        };
        (p.get(old) == cur).then_some(())?;
        let offset = p.set(dst);
        let IncDec { dst, old, delta: 1 } = p.take()? else {
            return None;
        };
        (p.get(old) == offset && dst == cursor).then_some(())?;
        let advanced = p.set(dst);
        let PutByVal { obj, key, val } = p.take()? else {
            return None;
        };
        ((p.get(obj), p.get(key), p.get(val)) == (1, offset, ch)).then_some(())?;
        advanced
    } else {
        let AddI8N { dst, src, imm: 1 } = p.take()? else {
            return None;
        };
        (p.get(src) == cur && dst == cursor).then_some(())?;
        p.set(dst)
    };
    let (Jmp { target } | Jmp32 { target }) = p.take()? else {
        return None;
    };
    (target == latch && p.get(0) == 0 && (!copy || p.get(1) == 1) && p.get(cursor) == advanced)
        .then_some(())?;
    p.forward(latch)?;
    let (JLess { a, b, target } | JLessN { a, b, target }) = p.take()? else {
        return None;
    };
    ((p.get(a), p.get(b), target) == (next, len, top)).then_some(())?;
    if copy {
        p.done()?;
    } else {
        let Ret(r) = p.take()? else { return None };
        (p.get(r) == advanced).then_some(())?;
    }
    Some(ic)
}

struct Word {
    nested_ic: u8,
    view_ic: u8,
    setter_ic: u8,
    offset_ic: u8,
    prior_ic: u8,
    advance_ic: u8,
    start_ic: u8,
    dv_ic: u8,
    len_ic: u8,
    len_atom: u16,
    pos_atom: u16,
    ensure_atom: u16,
    width: u32,
    limit: u32,
    regs: u32,
}

fn word<'a>(
    m: &'a PreparedModule<'_>,
    targets: Predictions<'_>,
    mut writer: Path<'_>,
    limit: Option<Path<'a>>,
) -> Option<Word> {
    let receiver = writer.this()?;
    let (amount, width) = writer.constant()?;
    matches!(width, 1 | 2 | 4 | 8).then_some(())?;
    let CallProp1 {
        dst,
        obj,
        a0,
        atom: ensure_atom,
        ic: nested_ic,
    } = writer.take()?
    else {
        return None;
    };
    ((writer.get(obj), writer.get(a0)) == (receiver, amount)).then_some(())?;
    let mut limit = if let Some(p) = limit {
        p
    } else {
        writer.child(m, targets, 1)?
    };
    writer.set(dst);
    let (view, view_atom, view_ic) = writer.read(receiver)?;
    let (setter, _, setter_ic) = writer.read(view)?;
    let (pos, pos_atom, offset_ic) = writer.read(receiver)?;
    let CallThis2 {
        dst,
        callee,
        this_r,
        a0,
        a1,
    } = writer.take()?
    else {
        return None;
    };
    ((
        writer.get(callee),
        writer.get(this_r),
        writer.get(a0),
        writer.get(a1),
    ) == (setter, view, pos, 0))
        .then_some(())?;
    writer.set(dst);
    let (old_pos, atom, prior_ic) = writer.read(receiver)?;
    (atom == pos_atom).then_some(())?;
    let advanced = match writer.f.insts.get(writer.next)?.op {
        IncDec { dst, old, delta: 1 } if width == 1 && writer.get(old) == old_pos => {
            writer.take()?;
            writer.set(dst)
        }
        _ => {
            let (step, by) = writer.constant()?;
            (by == width).then_some(())?;
            writer.sum(old_pos, step)?
        }
    };
    let advance_ic = writer.store(receiver, pos_atom, advanced)?;
    writer.done()?;

    let receiver = limit.this()?;
    let (pos, atom, start_ic) = limit.read(receiver)?;
    (atom == pos_atom).then_some(())?;
    let needed = limit.sum(pos, 0)?;
    let (view, atom, dv_ic) = limit.read(receiver)?;
    (atom == view_atom).then_some(())?;
    let (capacity, len_atom, len_ic) = limit.read(view)?;
    let JLess { a, b, .. } = limit.take()? else {
        return None;
    };
    ((limit.get(a), limit.get(b)) == (capacity, needed)).then_some(())?;
    limit.done()?;

    Some(Word {
        limit: limit.f.fn_id,
        regs: u32::from(writer.f.meta.num_regs) + u32::from(limit.f.meta.num_regs),
        nested_ic,
        view_ic,
        setter_ic,
        offset_ic,
        prior_ic,
        advance_ic,
        start_ic,
        dv_ic,
        len_ic,
        len_atom,
        pos_atom,
        ensure_atom,
        width,
    })
}

pub(crate) fn emit(
    out: &mut String,
    helpers: &mut String,
    module: Option<&PreparedModule<'_>>,
    fa: &FuncAnalysis,
    prefix: &str,
    feedback: Option<&PgoFeedback>,
) {
    let Some(module) = module else {
        return;
    };
    if !matches!(fa.insts.first().map(|i| i.op), Some(LoadThis(_))) {
        return;
    }
    let Some(targets) = predictions(module, feedback) else {
        return;
    };
    let Some(code) = plan(module, fa, prefix, targets, None) else {
        return;
    };
    helpers.push_str(&code);
    let id = fa.fn_id;
    let _ = writeln!(out, "    {{ uint32_t cost = {prefix}_encode_{id}(vm, fp, a0);
      if (cost) {{ vm->fuel_budget_left -= cost; *out_ret = ETAG_UNDEFINED; return DISPATCH_OK; }} }}");
}

fn plan(
    m: &PreparedModule<'_>,
    fa: &FuncAnalysis,
    prefix: &str,
    targets: Predictions<'_>,
    stream: Option<&str>,
) -> Option<String> {
    let mut root = Path::new(fa, 1)?;
    let self_ = root.this()?;
    let (captures, up) = root.captures::<2>()?;
    let Call1 { dst, callee, a0 } = root.take()? else {
        return None;
    };
    (root.get(a0) == 0).then_some(())?;
    let count_slot = up.iter().position(|&v| v == root.get(callee))?;
    let n = root.set(dst);
    let counter = root.child(m, targets, 1)?;
    let (ensure, ensure_atom, ensure_ic) = root.read(self_)?;
    let (extra, pad) = root.constant()?;
    (1..=255).contains(&pad).then_some(())?;
    let requested = root.sum(extra, n)?;
    root.method(self_, ensure, requested)?;
    let limit = root.child(m, targets, 1)?;
    let CallProp1 {
        dst,
        obj,
        a0,
        ic: header_ic,
        ..
    } = root.take()?
    else {
        return None;
    };
    ((root.get(obj), root.get(a0)) == (self_, n)).then_some(())?;
    root.set(dst);
    let mut header = root.child(m, targets, 1)?;
    let (bytes, _, bytes_ic) = root.read(self_)?;
    let (index, pos_atom, index_ic) = root.read(self_)?;
    let dispatch = root.call3([0, bytes, index])?;
    let route_slot = up.iter().position(|&v| v == dispatch)?;
    let mut router = root.child(m, targets, 3)?;
    let (current, atom, pos_ic) = root.read(self_)?;
    (atom == pos_atom).then_some(())?;
    let end = root.sum(current, n)?;
    let store_ic = root.store(self_, pos_atom, end)?;
    root.done()?;

    // Specialize just the short prefix. The bound, bias and reserved
    // space are constants read from the verified instructions.
    let receiver = header.this()?;
    let (cutoff, bound) = header.constant()?;
    let JLess { a, b, target } = header.take()? else {
        return None;
    };
    ((header.get(a), header.get(b)) == (0, cutoff) && (2..=256).contains(&bound)).then_some(())?;
    header.forward(target)?;
    let (write_fn, _, write_ic) = header.read(receiver)?;
    let (base, bias) = header.constant()?;
    (bias <= 256 - bound).then_some(())?;
    let byte = header.sum(base, 0)?;
    header.method(receiver, write_fn, byte)?;
    let writer = header.child(m, targets, 1)?;
    header.done()?;

    let write = writer.f.fn_id;
    let Word {
        nested_ic,
        view_ic,
        setter_ic,
        offset_ic,
        prior_ic,
        advance_ic,
        start_ic,
        dv_ic,
        len_ic,
        len_atom,
        pos_atom: position,
        ensure_atom: check,
        width: 1,
        limit: child,
        regs: word_regs,
        ..
    } = word(m, targets, writer, Some(limit))?
    else {
        return None;
    };
    (position == pos_atom && check == ensure_atom).then_some(())?;

    // The threshold lives in the particular closure, even for a single
    // monomorphic target. Check that captured value on every invocation.
    let (route_caps, env) = router.captures::<3>()?;
    let GetLength { dst, obj: 0 } = router.take()? else {
        return None;
    };
    (router.get(0) == 0).then_some(())?;
    let units = router.set(dst);
    let Gt { dst, a, b } = router.take()? else {
        return None;
    };
    (router.get(a) == units).then_some(())?;
    let threshold_slot = env.iter().position(|&v| v == router.get(b))?;
    let large = router.set(dst);
    let JFalse { cond, target } = router.take()? else {
        return None;
    };
    (router.get(cond) == large).then_some(())?;
    router.forward(target)?;
    let short = router.call3([0, 1, 2])?;
    let short_slot = env.iter().position(|&v| v == short)?;
    let copier = router.child(m, targets, 3)?;
    router.done()?;

    let regs = |p: &Path<'_>| usize::from(p.f.meta.num_regs);
    let slots = regs(&counter)
        .max(regs(&header) + word_regs as usize)
        .max(regs(&router) + regs(&copier));
    let root = fa.fn_id;
    let count = counter.f.fn_id;
    let copy = copier.f.fn_id;
    let route = router.f.fn_id;
    let ensure = child;
    let header = header.f.fn_id;
    let char_ic = ascii_loop(&m.view, counter, false)?;
    let copy_ic = ascii_loop(&m.view, copier, true)?;
    // @ref LLP 0037.000#111 — share one fixed backing proof for adjacent writes.
    let combined = u8::from(crate::transactions::enabled());

    let guard = format!(
        r#"
    uint8_t *obj = c + (uint32_t)self;
    uint32_t meta = rd_u32(obj), shape = rd_u32(obj + OFF_HDR_EXTRA), cap = meta >> 16;
    ENCODE_NEED(shape && (meta & (255u | FLAG_FROZEN | FLAG_IMMUTABLE_PROTO | FLAG_NON_EXTENSIBLE)) == CELL_OBJECT);
    const FuncExecMeta *fm = vm->funcs;
    const Pic4 *ics = fm[{root}].ics;
    ENCODE_NEED((closure & PTAG_MASK) == PTAG_OBJECT);
    const uint8_t *owner = c + (uint32_t)closure;
    ENCODE_NEED(*owner == CELL_CLOSURE && (rd_u32(owner) >> 16) >= {captures}u + 2u);
    const uint8_t *up = owner + OFF_CL_UPVALS + 4u * {captures}u;
    uint32_t count = rd_u32(up + 4u * {count_slot}), enc = rd_u32(up + 4u * {route_slot});
    ENCODE_NEED(count && !(count & STAG_MASK) && ENCODE_IS(PTAG_OBJECT | count, {count}));
    ENCODE_NEED(enc && !(enc & STAG_MASK) && ENCODE_IS(PTAG_OBJECT | enc, {route}));
    ENCODE_NEED((rd_u32(c + enc) >> 16) >= {route_caps}u + 3u);
    const uint8_t *captures = c + enc + OFF_CL_UPVALS + 4u * {route_caps}u;
    uint64_t threshold = unpack_sv(c, rd_u32(captures + 4u * {threshold_slot}));
    ENCODE_NEED(threshold < FIRST_TAG_BITS && (double)n <= u64_to_f64(threshold));
    uint32_t emit = rd_u32(captures + 4u * {short_slot});
    ENCODE_NEED(emit && !(emit & STAG_MASK) && ENCODE_IS(PTAG_OBJECT | emit, {copy}));

    // A stale cache can trigger a charged prototype walk even if the
    // other site already found the very same method on this receiver.
    uint64_t method, repeated;
    ENCODE_NEED(inline_pic_get_proto_synth(vm, c, SYNTH_SHAPE_STRING, fm[{count}].ics + {char_ic}, &method)
        && ibex_encode_builtin(c, method, BID_STRING_CHAR_CODE_AT));
    ENCODE_NEED(inline_pic_get_proto_synth(vm, c, SYNTH_SHAPE_STRING, fm[{copy}].ics + {copy_ic}, &repeated)
        && repeated == method);
    ENCODE_NEED(inline_pic_get_obj(vm, c, self, ics + {ensure_ic}, &method) && ENCODE_IS(method, {ensure}));
    ENCODE_NEED(inline_pic_get_obj(vm, c, self, fm[{write}].ics + {nested_ic}, &repeated) && repeated == method);
    ENCODE_NEED(inline_pic_get_obj(vm, c, self, ics + {header_ic}, &method) && ENCODE_IS(method, {header}));
    ENCODE_NEED(inline_pic_get_obj(vm, c, self, fm[{header}].ics + {write_ic}, &method) && ENCODE_IS(method, {write}));

    const Pic4 *write = fm[{write}].ics, *limit = fm[{ensure}].ics;
#if {combined}
    // Both distinct write PICs prove the same writable own field. The
    // incoming receiver and atom are the same for all intervening reads.
    uint8_t *pos=ENCODE_SLOT(ics + {store_ic});
    ENCODE_NEED(pos && pos==ENCODE_SLOT(write+{advance_ic}));
#else
    uint8_t *pos = ENCODE_SLOT(ics + {index_ic});
    ENCODE_NEED(pos && pos == ENCODE_SLOT(ics + {pos_ic}) && pos == ENCODE_SLOT(ics + {store_ic}));
    ENCODE_NEED(pos == ENCODE_SLOT(write + {offset_ic}) && pos == ENCODE_SLOT(write + {prior_ic}) &&
        pos == ENCODE_SLOT(write + {advance_ic}) && pos == ENCODE_SLOT(limit + {start_ic}));
#endif
    uint32_t packed = rd_u32(pos);
    ENCODE_NEED((packed & STAG_MASK) == STAG_SMI && packed <= INT32_MAX - 8u * (n + {pad}u));
    uint32_t idx = packed >> 3;
    uint8_t *viewp = ENCODE_SLOT(write + {view_ic}), *bytesp = ENCODE_SLOT(ics + {bytes_ic});
    ENCODE_NEED(viewp && bytesp && viewp == ENCODE_SLOT(limit + {dv_ic}));
    uint32_t view = rd_u32(viewp), bytes = rd_u32(bytesp);
    ENCODE_NEED(view && !(view & STAG_MASK) && c[view] == CELL_OBJECT && bytes && !(bytes & STAG_MASK));
    uint64_t dv = PTAG_OBJECT | view, extent;
    const PicEntry *pe = limit[{len_ic}].entries;
    ENCODE_NEED(pe->shape_id == vm->dataview_shape_id && pe->shape_id == rd_u32(c + view + OFF_HDR_EXTRA)
        && (uint8_t)pe->kind_epoch == PIC_DATAVIEW_BYTE_LEN && (rd_u32(c + view) >> 16) >= 3u);
    uint32_t backing = rd_u32(c + view + OFF_OBJ_SLOTS);
    ENCODE_NEED(backing && !(backing & STAG_MASK) && !(rd_u32(c + backing) & FLAG_AB_SHARED));
    ENCODE_NEED(ibex_aot_compact_get_by_id(vm, c, dv, {len_atom}u, limit + {len_ic}, &extent) == 1
        && extent < FIRST_TAG_BITS && u64_to_f64(extent) >= (double)(idx + {pad}u + n));
    ENCODE_NEED(inline_pic_get_obj(vm, c, dv, write + {setter_ic}, &method) &&
        ibex_encode_builtin(c, method, BID_DATAVIEW_SET_UINT8));
    uint8_t *data; uint32_t capacity; uint16_t kind;
    ENCODE_NEED({prefix}_ta_hoist_resolve(vm, c, PTAG_OBJECT | bytes, 1, &data, &capacity, &kind) &&
        kind == 0 && idx + 1 + n <= capacity);

"#
    );
    let mut code = String::from(include_str!("encode_region/checks.c"));
    let _ = writeln!(
        code,
        r#"
#define ENCODE_NEED(x) do {{ if (__builtin_expect(!(x), 0)) return 0; }} while (0)
#define ENCODE_IS(v,id) ibex_encode_closure(vm, (v), id, {prefix}_fn_##id)
#define ENCODE_SLOT(ic) ibex_encode_slot(obj, shape, cap, (ic))
"#
    );
    if let Some(stream) = stream {
        let _ = writeln!(
            code,
            r#"
static inline int {stream}_{root}(VmState *vm, Ib4Cursor *s, uint64_t closure, uint64_t str, uint64_t unused) {{
    uint8_t *c=vm->cage_base;
    uint64_t self=s->self;
    ENCODE_NEED(s->extra>={slots} && (str&PTAG_MASK)==PTAG_STRING);
    const uint8_t *raw=c+(uint32_t)str;
    ENCODE_NEED((rd_u32(raw)&(0xffu|FLAG_TWO_BYTE))==CELL_STRING_INLINE);
    uint32_t n=rd_u32(raw+OFF_HDR_EXTRA);
    ENCODE_NEED(n>0 && n<{bound}u && rd_u32(raw+OFF_STR_INLINE_BYTE_LEN)==n);
    if (!s->text || s->text!=closure || s->writer!={root}u) {{
        {guard}
        ENCODE_NEED(backing==rd_u32(c+bytes+OFF_TA_BUFFER) && ib4_cursor_bind(vm,s,pos,dv)
            && s->data==data && s->capacity==capacity);
        s->text=closure; s->writer={root}u; s->threshold=u64_to_f64(threshold);
    }}
    ENCODE_NEED(n<=s->threshold && ib4_cursor_room(s,{pad}u+n));
    uint8_t *dst=s->buf+s->pending;
    dst[0]=(uint8_t)({bias}u+n);
    const uint8_t *text=raw+OFF_STR_INLINE_DATA;
    for (uint32_t i=0;i<n;++i) {{ ENCODE_NEED(text[i]<128); dst[i+1]=text[i]; }}
    s->pending+=1u+n;
    s->cost+=7u+2u*n;
    return 1;
}}
"#
        );
    } else {
        let _ = writeln!(
            code,
            r#"
static __attribute__((noinline)) uint32_t {prefix}_encode_{root}(VmState *vm, CallFrame *fp, uint64_t str) {{
    uint8_t *c = vm->cage_base;
    uint64_t self = fp->this_val, closure = fp->closure;
    ENCODE_NEED(!vm->gc_stress && vm->aot_depth + 3 <= IBEX_AOT_MAX_DEPTH &&
        vm->frames_end - fp > 3 && vm->reg_stack_end - (fp->regs + fp->num_regs) >= {slots});
    ENCODE_NEED((str & PTAG_MASK) == PTAG_STRING && (self & PTAG_MASK) == PTAG_OBJECT);
    const uint8_t *raw = c + (uint32_t)str;
    ENCODE_NEED((rd_u32(raw) & (0xffu | FLAG_TWO_BYTE)) == CELL_STRING_INLINE);
    uint32_t n = rd_u32(raw + OFF_HDR_EXTRA);
    // Two loops, seven guest entries including the nested one-byte capacity check.
    ENCODE_NEED(n > 0 && n < {bound}u && rd_u32(raw + OFF_STR_INLINE_BYTE_LEN) == n &&
        vm->fuel_budget_left > 7u + 2u * n);
    const uint8_t *text = raw + OFF_STR_INLINE_DATA;
    for (uint32_t i = 0; i < n; i++) ENCODE_NEED(text[i] < 128);

    {guard}
    // The DataView helper fails before its first effect. After a successful
    // store, only a private Uint8 copy and an immediate integer store remain.
#if {combined}
    // Only a fixed private binding with the same origin and extent may
    // share the write proof. Guard capacity and live .setUint8 above.
    uint32_t start=rd_u32(c+view+OFF_OBJ_SLOTS+4u);
    uint32_t limit_word=rd_u32(c+view+OFF_OBJ_SLOTS+8u);
    if (vm->dataview_shape_id && backing==rd_u32(c+bytes+OFF_TA_BUFFER) &&
        (start & STAG_MASK)==STAG_SMI && (limit_word & STAG_MASK)==STAG_SMI &&
        ((start|limit_word)>>31)==0u && (start>>3)==rd_u32(c+bytes+OFF_TA_BYTE_OFFSET) &&
        (limit_word>>3)==capacity && capacity==rd_u32(c+bytes+OFF_TA_BYTE_LEN) &&
        (uint64_t)(start>>3)+capacity<=rd_u32(c+backing+OFF_HDR_EXTRA)) {{
        data[idx]=(uint8_t)({bias}u+n);
    }} else
#endif
    {{
    uint64_t args[2] = {{f64_to_u64((double)idx), f64_to_u64((double)({bias}u + n))}}, ignored;
    ENCODE_NEED(ibex_try_call_dataview_fast(vm, c, BID_DATAVIEW_SET_UINT8, dv, args, 2u, &ignored));
    }}
    memcpy(data + idx + 1, text, n);
    packed += 8u * (n + 1u);
    memcpy(pos, &packed, 4);
    return 7u + 2u * n;
}}
"#
        );
    }
    code.push_str("\n#undef ENCODE_NEED\n#undef ENCODE_IS\n#undef ENCODE_SLOT\n");
    Some(code)
}
