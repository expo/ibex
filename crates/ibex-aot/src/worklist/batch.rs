//! @ref LLP 0037.000#105 — append a complete checked source range to a private worklist.
use super::*;

// A reverse append to a virtual stack has no user-visible effects. Leave its
// original loop in place for atypical arrays and entries from the side.
pub(super) fn lower(
    f: &FuncAnalysis,
    base: usize,
    stack: u8,
    records: Option<&records::Records>,
    segmented: bool,
    journal: bool,
) -> Option<String> {
    let code = f.insts.get(base..)?;
    let GetLength {
        obj: source,
        dst: len,
    } = code.first()?.op
    else {
        return None;
    };
    let AddI8N {
        dst: index,
        src,
        imm: -1,
    } = code.get(1)?.op
    else {
        return None;
    };
    if src != len
        || source == len
        || source == index
        || source == stack
        || len == stack
        || index == stack
    {
        return None;
    }
    let (cmp, lower, enter) = match (code.get(2)?.op, code.get(3)?.op) {
        (LoadZero(x), JLeN { a, b, target }) if a == x && b == index => (x, None, target),
        (Ge { dst, a, b }, JTrue { cond, target }) if a == index && dst == cond => {
            (dst, Some(b), target)
        }
        _ => return None,
    };
    let Jmp { target: exit } = code.get(4)?.op else {
        return None;
    };
    let GetById {
        obj, dst: method, ..
    } = code.get(5)?.op
    else {
        return None;
    };
    let GetByVal {
        obj: array,
        key,
        dst: item,
    } = code.get(6)?.op
    else {
        return None;
    };
    if enter != code[5].pc || obj != stack || array != source || key != index {
        return None;
    }
    let mut keep = vec![stack, source, index];
    if let Some(r) = lower {
        keep.push(r);
    }
    let (end, record, push) = if let Some(records) = records {
        let NewObjectWithBuffer { dst: row, .. } = code.get(7)?.op else {
            return None;
        };
        let &[first, second] = records.pairs.get(&code[7].pc)?;
        if second != item || first == item || first == len || first == index || first == stack {
            return None;
        }
        keep.push(first);
        (10, row, format!("pending[n]=v{first}; second[n++]=value;"))
    } else {
        (
            7,
            item,
            if journal {
                "WL_REQUIRE(wl_stage(value)); pending[n++]=value;"
            } else {
                "pending[n++]=value;"
            }
            .to_owned(),
        )
    };
    let CallThis1 {
        dst,
        callee,
        this_r,
        a0,
    } = code.get(end)?.op
    else {
        return None;
    };
    if callee != method || this_r != stack || a0 != record {
        return None;
    }
    if !matches!(code.get(end+1)?.op,AddI8N{dst,src,imm:-1} if dst==index&&src==index)
        || !matches!(code.get(end+2)?.op,Jmp{target} if target==code[2].pc)
        || code.get(end + 3)?.pc != exit
    {
        return None;
    }
    // No write may replace an input or escape through loop temporaries.
    let live = f.live_in_at_pc(exit);
    let mut temporary = vec![cmp, method, item, dst];
    if records.is_some() {
        temporary.push(record)
    }
    if live.contains(len)
        || live.contains(index)
        || temporary
            .iter()
            .any(|&r| keep.contains(&r) || live.contains(r))
        || method == item
        || method == record
        || lower == Some(index)
        || lower == Some(stack)
        || lower == Some(len)
    {
        return None;
    }
    // Avoid reading an elided concatenation, even as the first field of a record.
    if let Some(lazy) = records.and_then(|p| p.lazy)
        && code[..end + 3].iter().any(|i| {
            let (uses, defs) = op_use_def(i.op, f.meta.num_regs);
            uses.contains(lazy) || defs.contains(lazy)
        })
    {
        return None;
    }
    let mut guard = lower.map_or_else(String::new, |r| format!("v{r}==0 && "));
    // @ref LLP 0037.000#68 — the live worklist is the only receiver
    // changed inside a segment. Never batch reads through an alias.
    if segmented {
        write!(guard, "v{source}!=last->avoid && ").unwrap();
    }
    Some(format!(
        r#"
    if ({guard}WL_TAG(v{source},PTAG_OBJECT)) {{
        const uint8_t *a=cage+(uint32_t)v{source};
        uint32_t h=rd_u32(a);
        if((h & (255u|FLAG_ARRAY_HAS_INDEX_PROPS))==CELL_ARRAY && (h>>16)==1) {{
            uint32_t size=rd_u32(a+OFF_HDR_EXTRA), st=rd_u32(a+OFF_ARR_STORAGE);
            if (!size) goto wl_{exit};
            WL_REQUIRE(size<*left && size<={MAX_WORK}u-n && st && cage[st]==CELL_SV_ARRAY &&
                size<=rd_u32(cage+st+OFF_SVA_LEN) && size<=rd_u32(cage+st+OFF_HDR_EXTRA));
            *left-=size;
            while(size) {{
                uint32_t sv=rd_u32(cage+st+OFF_SVA_SLOTS+4*(--size));
                WL_REQUIRE(sv!=SV_EMPTY);
                uint64_t value=unpack_sv(cage,sv);
                {push}
            }}
            goto wl_{exit};
        }}
    }}
"#
    ))
}
