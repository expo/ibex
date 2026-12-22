use super::*;

#[derive(Clone, Copy)]
pub(super) struct Peek {
    pub(super) child: u32,
    field: u16,
    read_ic: u8,
    top: u16,
    top_ic: u8,
    type_ic: u8,
    key: u16,
    slot: u8,
}

pub(super) fn peek(f: &FuncAnalysis, edges: &BTreeMap<Key, u32>) -> Option<Peek> {
    if f.meta.num_params != 0
        || !f.handlers.is_empty()
        || f.has_loops
        || f.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
            != 0
    {
        return None;
    }
    let [load, cap, read, len, zero, test, ..] = &f.insts[..] else {
        return None;
    };
    let LoadThis(this) = load.op else { return None };
    let GetUpval {
        dst: expected,
        idx: slot,
    } = cap.op
    else {
        return None;
    };
    let GetById {
        dst: stack,
        obj,
        atom: field,
        ic: read_ic,
    } = read.op
    else {
        return None;
    };
    let GetLength {
        dst: size,
        obj: recv,
    } = len.op
    else {
        return None;
    };
    let LoadZero(z) = zero.op else { return None };
    let JLess { a, b, target } = test.op else {
        return None;
    };
    if obj != this
        || recv != stack
        || a != z
        || b != size
        || target <= test.pc
        || this == expected
        || [stack, size, z]
            .iter()
            .any(|r| *r == this || *r == expected)
        || z == size
    {
        return None;
    }
    let start = *f.pc_to_idx.get(&target)?;
    let [again, call, key, eq, ret, ..] = &f.insts[start..] else {
        return None;
    };
    let GetById {
        dst: owner,
        obj,
        atom,
        ..
    } = again.op
    else {
        return None;
    };
    let CallProp0 {
        dst: state,
        obj: base,
        atom: top,
        ic: top_ic,
    } = call.op
    else {
        return None;
    };
    let GetById {
        dst: tag,
        obj: from,
        atom: key,
        ic: type_ic,
    } = key.op
    else {
        return None;
    };
    let StrictEq { dst: ok, a, b } = eq.op else {
        return None;
    };
    if obj != this
        || atom != field
        || base != owner
        || from != state
        || a != tag
        || b != expected
        || [owner, state, tag].contains(&expected)
        || ret.op != Ret(ok)
    {
        return None;
    }
    let child = *edges.get(&(f.fn_id, call.pc))?;
    Some(Peek {
        child,
        field,
        read_ic,
        top,
        top_ic,
        type_ic,
        key,
        slot,
    })
}

impl Peek {
    pub(super) fn emit(&self, out: &mut String, p: &str, id: u32) {
        let Self {
            child,
            field,
            read_ic,
            top,
            top_ic,
            type_ic,
            key,
            slot,
        } = *self;
        writeln!(
            out,
            r#"
    uint64_t stack,top,tag;
    TxCache *cache=journal->cache;
    if (cache->function!={id}u) {{cache->index.base.shape=0;cache->function={id}u;}}
    if (*left<=2u || (rd_u32(cl)>>16)<={slot}u ||
        !vf_read(vm,self,ic+{read_ic},{field}u,&stack) ||
        vm->funcs[{child}].aot_fn!={p}_fn_{child} ||
        !act_index(vm,fp,stack,ic+{top_ic},{child}u,&cache->index,&top,tx_getter) ||
        !vf_read(vm,top,ic+{type_ic},{key}u,&tag))return 0;
    uint64_t expected=unpack_sv(cage,rd_u32(cl+OFF_CL_UPVALS+4u*{slot}u));
    if ((tag&PTAG_MASK)!=PTAG_STRING || (expected&PTAG_MASK)!=PTAG_STRING) return 0;
    if (tag!=expected && rd_u32(cage+(uint32_t)tag+4)==rd_u32(cage+(uint32_t)expected+4))return 0;
    *left-=2; *result=tag==expected?ETAG_TRUE:ETAG_FALSE;
    cache->stack=stack;cache->top=top;cache->atom={top}u;
    return 1;
}}"#
        )
        .unwrap()
    }
}

// Start from a successful region return. Follow only immediate forward jumps,
// then a reset, a read, and a proven taken indexed method edge.
fn forward(f: &FuncAnalysis, i: usize) -> Option<usize> {
    let t = f.insts.get(i)?;
    match t.op {
        Jmp { target } | Jmp32 { target } if target > t.pc => f.pc_to_idx.get(&target).copied(),
        _ => Some(i),
    }
}
pub(super) fn continuation(
    f: &FuncAnalysis,
    pc: usize,
    edges: &BTreeMap<Key, u32>,
    p: &str,
) -> Option<(usize, String)> {
    let a = forward(f, f.pc_to_idx.get(&pc)? + 1)?;
    let [reset, read, ..] = &f.insts[a..] else {
        return None;
    };
    let CallProp0 {
        dst: dead, obj, ic, ..
    } = reset.op
    else {
        return None;
    };
    let GetById {
        dst: stack,
        obj: base,
        ic: field,
        ..
    } = read.op
    else {
        return None;
    };
    if obj != base || dead == obj || f.live_after[a].contains(dead) {
        return None;
    }
    let kid = *edges.get(&(f.fn_id, reset.pc))?;
    let i = forward(f, a + 2)?;
    let [len, zero, test, ..] = &f.insts[i..] else {
        return None;
    };
    let GetLength {
        dst: size,
        obj: recv,
    } = len.op
    else {
        return None;
    };
    let LoadZero(z) = zero.op else { return None };
    let JLess { a, b, target } = test.op else {
        return None;
    };
    let j = *f.pc_to_idx.get(&target)?;
    let CallProp0 {
        dst: top,
        obj: owner,
        atom,
        ..
    } = f.insts[j].op
    else {
        return None;
    };
    if j >= i
        || recv != stack
        || owner != stack
        || (a, b) != (z, size)
        || z == size
        || [z, size].contains(&stack)
        || f.live_after[j].contains(z)
        || f.live_after[j].contains(size)
    {
        return None;
    }
    // If the reset belongs to the indexed receiver or its method holder,
    // the checked fact must die before crossing that write.
    let end = j + 1;
    let retry = len.pc;
    if !f.cfg_label_pcs.contains(&retry) || end >= f.insts.len() {
        return None;
    }
    Some((
        end,
        format!(
            r#"
        if (budget>4u && tx_cache_{pc}.stack && tx_cache_{pc}.atom=={atom}u &&
            tx_cache_{pc}.stack!=r{obj} && tx_cache_{pc}.index.base.method.holder!=(uint32_t)r{obj} &&
            vm->funcs[{kid}].aot_fn=={p}_fn_{kid} &&
            act_reset(vm,fp,r{obj},ics+{ic},{kid}u,&tx_cache_{pc}.reset,&r{stack},ics+{field})) {{
            --budget;
            if (r{stack}==tx_cache_{pc}.stack) {{
                r{top}=tx_cache_{pc}.top; budget-=3u;
                goto tx_resume_{end};
            }}
            goto L_pc_{retry};
        }}
"#
        ),
    ))
}
