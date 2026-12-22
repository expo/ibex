//! @ref LLP 0037.000#102 — prove a short string dispatch before entering an effectful child.
//!
//! The profile chooses a candidate. The prefix interpreter checks every admitted
//! bytecode edge. For each input length it follows the all-unequal path, then
//! replays each literal tested along that path as an exact input. This partitions
//! the domain even if a matched literal branches to another string comparison.
use crate::analyze::DecodedOp::*;
use crate::emit::EmitCtx;
use ibex_bc::spec::{TYPEOF_TAG_NEGATE, TYPEOF_TAG_STRING};
use ibex_bc::{ModuleView, decode_inst};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Value {
    Unknown,
    Arg(u8),
    Capture(u8),
    Undef,
    Number(i8),
    Literal(u32),
}

#[derive(PartialEq, Eq)]
struct Tail {
    pc: usize,
    post: usize,
    slot: u8,
    dst: u8,
    args: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Search {
    ic: u8,
    atom: u16,
    needle: u8,
}

#[derive(Default)]
struct Guards {
    literals: BTreeSet<u32>,
    search: Option<Search>,
}

struct Trace {
    guards: Guards,
    tested: BTreeSet<u64>,
    key: u8,
    tail: Tail,
}

fn ascii<'a>(view: &ModuleView<'a>, id: u32) -> Option<&'a [u8]> {
    let entry = view.string_entry(id)?;
    (!entry.is_two_byte && entry.raw.is_ascii()).then_some(entry.raw)
}

// Tag the length so an embedded or trailing NUL never aliases a shorter key.
fn word(s: &[u8]) -> u64 {
    let mut bytes = [0u8; 8];
    bytes[..s.len()].copy_from_slice(s);
    bytes[7] = s.len() as u8;
    u64::from_le_bytes(bytes)
}

const NOT_STRING: u8 = TYPEOF_TAG_NEGATE | TYPEOF_TAG_STRING;

fn trace(
    view: &ModuleView<'_>,
    code: &[u8],
    argc: u8,
    len: u8,
    exact: Option<u64>,
) -> Option<Trace> {
    use Value::*;
    let mut regs = [Unknown; 256];
    for i in 0..argc {
        regs[i as usize] = Arg(i);
    }
    let mut key = None;
    let mut guards = Guards::default();
    let mut tested = BTreeSet::new();
    let mut pc = 0;
    // Reject large traces before they can expand the emitted literal guards.
    for _ in 0..128 {
        let ins = decode_inst(code, pc).ok()?;
        let mut next = pc + ins.len;
        match ins.op {
            Mov { dst, src } => regs[dst as usize] = regs[src as usize],
            GetUpval { dst, idx } => regs[dst as usize] = Capture(idx),
            GetUpvals { dst, start, count } => {
                for i in 0..count {
                    regs[dst.checked_add(i)? as usize] = Capture(start.checked_add(i)?);
                }
            }
            LoadStr { dst, sid } => {
                guards.literals.insert(sid);
                regs[dst as usize] = Literal(sid);
            }
            LoadI8 { dst, imm } => regs[dst as usize] = Number(imm),
            LoadUndef(dst) => regs[dst as usize] = Undef,
            // Inverted typeof-string branches fall through under the entry guard.
            JTypeOf {
                src,
                tag: NOT_STRING,
                ..
            } => {
                let Arg(i) = regs[src as usize] else {
                    return None;
                };
                if key.replace(i).is_some_and(|old| old != i) {
                    return None;
                }
            }
            GetLength { dst, obj } if regs[obj as usize] == Arg(key?) => {
                regs[dst as usize] = Number(len as i8);
            }
            Jmp { target } => next = target,
            JStrictEqI8 { a, imm, target } => {
                let Number(x) = regs[a as usize] else {
                    return None;
                };
                if x == imm {
                    next = target;
                }
            }
            JLessN { a, b, target } | JStrictEq { a, b, target } => {
                let equal = matches!(ins.op, JStrictEq { .. });
                let take = match (regs[a as usize], regs[b as usize]) {
                    (Number(x), Number(y)) => {
                        if equal {
                            x == y
                        } else {
                            x < y
                        }
                    }
                    (Arg(i), Literal(id)) if equal && key == Some(i) => {
                        let text = ascii(view, id)?;
                        if text.len() != len as usize {
                            false
                        } else {
                            tested.insert(word(text));
                            exact == Some(word(text))
                        }
                    }
                    _ => return None,
                };
                if take {
                    next = target;
                }
            }
            CallProp1 {
                dst,
                obj,
                a0,
                atom,
                ic,
            } if regs[obj as usize] == Arg(key?) => {
                let Literal(id) = regs[a0 as usize] else {
                    return None;
                };
                let &[needle] = ascii(view, id)? else {
                    return None;
                };
                if guards.search.is_some() || ascii(view, atom.into())? != b"indexOf" {
                    return None;
                }
                guards.search = Some(Search { ic, atom, needle });
                regs[dst as usize] = Number(-1);
            }
            Call { base, dst, argc } => {
                let Capture(slot) = regs[base as usize] else {
                    return None;
                };
                if regs[base.checked_add(1)? as usize] != Undef
                    || !matches!(decode_inst(code, next).ok()?.op, Ret(r) if r == dst)
                {
                    return None;
                }
                let mut args = Vec::new();
                for i in 0..argc {
                    let Arg(arg) = regs[base.checked_add(2)?.checked_add(i)? as usize] else {
                        return None;
                    };
                    args.push(arg);
                }
                return Some(Trace {
                    guards,
                    tested,
                    key: key?,
                    tail: Tail {
                        pc,
                        post: next,
                        slot,
                        dst,
                        args,
                    },
                });
            }
            _ => return None,
        }
        if next <= pc {
            return None;
        }
        pc = next;
    }
    None
}

struct Plan {
    wrapper: u32,
    child: u32,
    regs: u16,
    key: u8,
    tail: Tail,
    search: Option<Search>,
    defaults: Vec<Guards>,
    exceptions: BTreeMap<u64, Option<Guards>>,
}

fn plan(ctx: &EmitCtx<'_>, pc: usize) -> Option<Plan> {
    let profile = ctx.feedback?;
    let idx = ctx
        .fa
        .insts
        .binary_search_by_key(&pc, |inst| inst.pc)
        .ok()?;
    let site = &ctx.fa.insts[idx];
    let Call { argc, .. } = site.op else {
        return None;
    };
    let &(wrapper, hits) = profile
        .mono_calls
        .get(&(ctx.fa.fn_id, (pc + site.len - 1) as u32))?;
    if ctx.hints.compiled_fns.contains(&wrapper) {
        return None;
    }
    let meta = ctx.view.function_meta(wrapper)?;
    // Do not spread an unselected body over cold callers. Require at least
    // one incoming observation per wrapper byte and a frequently taken tail.
    if meta.exc_count != 0
        || meta.flags != 0
        || meta.num_params != u16::from(argc)
        || hits < u64::from(meta.code_len)
    {
        return None;
    }
    ibex_bc::verify_function(ctx.view, wrapper).ok()?;
    let code = ctx.view.function_code(&meta)?;
    let first = trace(ctx.view, code, argc, 1, None)?;
    let &(child, calls) = profile
        .mono_calls
        .get(&(wrapper, (first.tail.post - 1) as u32))?;
    if calls < hits.div_ceil(2) || !ctx.hints.compiled_fns.contains(&child) {
        return None;
    }
    let target = ctx.view.function_meta(child)?;
    if target.flags != 0
        || target.num_params as usize != first.tail.args.len()
        || target.num_regs < target.num_params
    {
        return None;
    }
    let mut p = Plan {
        wrapper,
        child,
        key: first.key,
        regs: target.num_regs,
        tail: first.tail,
        search: first.guards.search,
        defaults: Vec::new(),
        exceptions: BTreeMap::new(),
    };
    for n in 1..=7 {
        let path = trace(ctx.view, code, argc, n, None)?;
        if path.key != p.key || path.tail != p.tail || path.guards.search != p.search {
            return None;
        }
        for key in path.tested {
            let matching = trace(ctx.view, code, argc, n, Some(key))
                .filter(|x| {
                    x.key == p.key
                        && x.tail == p.tail
                        && (x.guards.search.is_none() || x.guards.search == p.search)
                })
                .map(|x| x.guards);
            p.exceptions.insert(key, matching);
        }
        p.defaults.push(path.guards);
    }
    // Bound duplicated materialization checks even for long chains of
    // forwarding literals. Only the pure prefix is worth duplicating.
    let checks: usize = p
        .defaults
        .iter()
        .chain(p.exceptions.values().flatten())
        .map(|g| g.literals.len())
        .sum();
    (!p.exceptions.is_empty() && p.exceptions.len() <= 64 && checks <= 256).then_some(p)
}

// Loading an unmaterialized literal can allocate. Keep that cold execution in
// the VM instead of speculating across a possible collection or OOM.
fn emit_guards(out: &mut String, g: &Guards) {
    out.push_str("accept = 1");
    for sid in &g.literals {
        let _ = write!(out, " && vm->mod_strings[{sid}u]");
    }
    let _ = writeln!(out, "; search = {}; break;", u8::from(g.search.is_some()));
}

pub(crate) fn emit(out: &mut String, ctx: &EmitCtx<'_>, pc: usize) {
    const SLOW: &str = "_cst = ibex_aot_dispatch_interpreted(vm, _nxt, _cfid, &_cret);";
    let Some(p) = plan(ctx, pc) else {
        let _ = writeln!(out, "              else {{ {SLOW} }}");
        return;
    };
    let Plan {
        wrapper,
        child,
        key,
        regs,
        tail,
        ..
    } = p;
    let Tail {
        pc,
        post,
        slot,
        dst,
        args,
    } = tail;
    let prefix = ctx.prefix;
    let argc = args.len();
    let length = post - pc;
    let _ = writeln!(
        out,
        r#"              else {{
    int forwarded = 0;
    do {{
        if (_cfid != {wrapper}u || vm->gc_stress || budget <= 1u ||
            vm->aot_depth >= IBEX_AOT_MAX_DEPTH || _nxt + 1 >= vm->frames_end) break;
        uint64_t *nr = _nxt->regs + _nxt->num_regs;
        if (vm->reg_stack_end - nr < {regs}) break;
        uint8_t *base = vm->cage_base;
        uint64_t arg = _nxt->regs[{key}];
        if ((arg & PTAG_MASK) != PTAG_STRING) break;
        const uint8_t *s = base + (uint32_t)arg, *bytes;
        uint32_t n, count;
        if ((rd_u32(s) & FLAG_TWO_BYTE) || !str_raw_view(vm, base, s, rd_u32(s), &bytes, &n, &count)
            || !n || n > 7 || count != n) break;
        uint64_t word = (uint64_t)n << 56;
        for (unsigned i = 0; i < n; i++) word |= (uint64_t)bytes[i] << (i * 8);
        int accept = 0, search = 0;
        switch (word) {{"#
    );
    for (key, guards) in p.exceptions {
        let _ = write!(out, "        case UINT64_C({key}): ");
        if let Some(g) = guards {
            emit_guards(out, &g);
        } else {
            out.push_str("break;\n");
        }
    }
    out.push_str("        default: switch (n) {\n");
    for (idx, guards) in p.defaults.iter().enumerate() {
        let _ = write!(out, "            case {}: ", idx + 1);
        emit_guards(out, guards);
    }
    out.push_str("        }}\n        if (!accept) break;\n");
    if let Some(Search { atom, ic, needle }) = p.search {
        let _ = writeln!(
            out,
            r#"        if (search) {{
            uint64_t method;
            if (memchr(bytes, {needle}, n) || !aot_get_callee(vm, base, arg, {atom}u, _cfm->ics + {ic}u, &method)
                || (method & PTAG_MASK) != PTAG_OBJECT) break;
            const uint8_t *m = base + (uint32_t)method;
            if (*m != CELL_NATIVE_FN || rd_u32(m + 4) != BID_STRING_INDEX_OF ||
                (rd_u32(m) & FLAG_NF_BOUND_PTR) || rd_u32(m + OFF_NF_BOUND_CAP)) break;
        }}"#
        );
    }
    let _ = writeln!(
        out,
        r#"        const uint8_t *cl = base + (uint32_t)_nxt->closure;
        if (*cl != CELL_CLOSURE || (rd_u32(cl) >> 16) <= {slot}u) break;
        uint32_t cv = rd_u32(cl + 24 + 4 * {slot}u);
        if (!cv || (cv & 7u)) break;
        const uint8_t *closure = base + cv;
        FuncExecMeta *target = &vm->funcs[{child}u];
        if (*closure != CELL_CLOSURE || rd_u32(closure + 4) != {child}u ||
            rd_u32(closure + OFF_CL_MOD_ID) != vm->cur_module_id ||
            !target->code || target->aot_fn != {prefix}_fn_{child}) break;
        CallFrame *next = _nxt + 1;
        *next = (CallFrame){{ .saved_ip = _cfm->code + {post}u, .saved_regs = _nxt->regs, .saved_ics = _cfm->ics,
            .regs = nr, .closure = PTAG_OBJECT | cv, .this_val = ETAG_UNDEFINED, .fn_id = {child}u,
            .num_regs = {regs}u, .dst_reg = {dst}u, .call_len = {length}u, .argc = {argc}u, .mod_id = vm->cur_module_id }};"#
    );
    for (i, src) in args.iter().enumerate() {
        let _ = writeln!(out, "        nr[{i}] = _nxt->regs[{src}];");
    }
    // Only the returned register is live in the wrapper after this call.
    // Leave its real frame below the child for stack traces, GC and VM resume.
    // Once the child starts, even a throw or pause must never replay the prefix.
    let _ = writeln!(
        out,
        r#"        {prefix}_fill_undef(nr, {argc}u, {regs}u);
        CallFrame *entry = vm->entry_fp;
        vm->entry_fp = _nxt;
        vm->cur_ip = _cfm->code + {pc}u;
        vm->status = DISPATCH_OK;
        _cst = ibex_dispatch_call_aot(vm, _nxt, next, target->code, {prefix}_fn_{child}, &budget, &_cret);
        vm->entry_fp = entry;
        forwarded = 1;
    }} while (0);
    if (!forwarded) {{ {SLOW} }}
              }}"#
    );
}
