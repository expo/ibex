//! @ref LLP 0037.000#70 — numeric reductions over a read-only guest call.
//! Cache successful projections only between effects. The real loop
//! header remains the recovery point for the first uncommitted element.
use super::{Plan, RegSet, op_use_def};
use crate::{analyze::DecodedOp::*, fast_leaf::region::Site};
use std::fmt::Write;

pub(super) fn emit(p: &Plan<'_>, source: u8, len: u8, modified: RegSet) -> Option<String> {
    let ctx = p.ctx;
    let f = ctx.fa;
    let (top, index) = (p.top, p.index);
    let live = f.live_in[top];
    let ops = f.insts.get(top + 3..p.commit)?;
    let GetByVal {
        dst: item,
        obj,
        key,
    } = ops.first()?.op
    else {
        return None;
    };
    let call = ops.get(1)?;
    let Call1 {
        dst: result,
        callee,
        a0,
    } = call.op
    else {
        return None;
    };
    let Site::Pure { kid, depth, slots } = ctx.regions?.at(f.fn_id, call.pc)? else {
        return None;
    };
    if obj != source
        || key != index
        || a0 != item
        || [source, callee]
            .iter()
            .any(|&r| r == index || modified.contains(r) || !live.contains(r))
        || live.contains(item)
        || live.contains(result)
    {
        return None;
    }

    // Fuse an optional length read. Neither the compressed input nor the
    // unprojected return may escape into the arithmetic or the next turn.
    let (dst,skip,convert) = match ops.get(2)?.op {
        GetLength{dst,obj} if obj==result => (dst,3,
            "if ((v&PTAG_MASK)!=PTAG_STRING && ((v&PTAG_MASK)!=PTAG_OBJECT || cage[(uint32_t)v]!=CELL_ARRAY)) break;
            output=(double)rd_u32(cage+(uint32_t)v+OFF_HDR_EXTRA);"),
        _ => (result,2,"if (v>=FIRST_TAG_BITS) break; output=u64_to_f64(v);"),
    };
    let mut nums = RegSet::EMPTY;
    nums.insert(index);
    nums.insert(len);
    nums.remove(item);
    nums.remove(result);
    nums.insert(dst);
    let mut incoming = RegSet::EMPTY;
    let mut arithmetic = String::new();
    for op in &ops[skip..] {
        let (inputs, defs) = op_use_def(op.op, f.meta.num_regs);
        for reg in inputs.difference(nums).iter() {
            if !live.contains(reg) || reg == source || reg == callee {
                return None;
            }
            incoming.insert(reg);
        }
        nums.union_with(inputs.union(defs));
        let statement = match op.op {
            AddI8N { dst, src, imm } => format!("d{dst}=d{src}+({imm});"),
            Add { dst, a, b } | AddN { dst, a, b } => format!("d{dst}=d{a}+d{b};"),
            Mul { dst, a, b } | MulN { dst, a, b } => format!("d{dst}=d{a}*d{b};"),
            Mov { dst, src } => format!("d{dst}=d{src};"),
            _ => return None,
        };
        writeln!(arithmetic, "        {statement}").ok()?;
    }
    let carried = modified.intersect(live);
    if !carried.difference(nums).is_empty() || carried.is_empty() {
        return None;
    }
    let prefix = ctx.prefix;
    let mut s = format!(
        "    {{ double start = u64_to_f64(r{index}); PackedRows a;
    if (vm->gc_stress || (r{index}>>63) || !(start>=0.0 && start<4294967295.0) ||
        (double)(uint32_t)start!=start || !row_view(cage,r{source},0,&a) ||
        vm->aot_depth+{depth}u>IBEX_AOT_MAX_DEPTH || vm->frames_end-fp<={depth} ||
        vm->reg_stack_end-(fp->regs+fp->num_regs)<{slots}) goto stop_rows_{top};
    uint32_t pos=(uint32_t)start;
    uint64_t memo[32]={{0}};
    double values[32];\n"
    );
    for r in nums.iter() {
        if incoming.contains(r) {
            writeln!(
                s,
                "    if (r{r}>=FIRST_TAG_BITS) goto stop_rows_{top}; double d{r}=u64_to_f64(r{r});"
            )
            .ok()?;
        } else {
            writeln!(s, "    double d{r}=0.0;").ok()?;
        }
    }
    // Unchanged backing and no GC make the exact packed word a proof
    // of identical input. A zero charge is the empty sentinel, even for
    // a valid zero key. Reserve one backedge before attempting the call.
    writeln!(s,"    for (;pos<a.length && budget>1u; ++pos) {{
        uint32_t sv=rd_u32(a.slots+(size_t)pos*4u);
        if (sv==SV_EMPTY) break;
        uint32_t ix=((sv>>3)^(sv>>10))&31u;
        uint64_t entry=memo[ix];
        uint32_t ticks=(uint32_t)(entry>>32);
        double output;
        if (ticks && (uint32_t)entry==sv) {{
            if (ticks>=budget-1u) break;
            output=values[ix];
        }} else {{
            uint32_t left=budget-1u;
            uint64_t v;
            if (!{prefix}_region_{kid}(vm,cage,r{callee},ETAG_UNDEFINED,unpack_sv(cage,sv),ETAG_UNDEFINED,ETAG_UNDEFINED,&left,&v)) break;
            {convert}
            ticks=budget-1u-left;
            memo[ix]=((uint64_t)ticks<<32)|sv;
            values[ix]=output;
        }}
        d{index}=(double)pos;").ok()?;
    if nums.contains(len) {
        writeln!(s, "        d{len}=(double)a.length;").ok()?;
    }
    writeln!(
        s,
        "        d{dst}=output;
{arithmetic}        budget-=ticks+1u;
    }}
    if (pos!=(uint32_t)start) {{
        r{index}=f64_to_u64((double)pos);"
    )
    .ok()?;
    for reg in carried.iter() {
        writeln!(s, "        r{reg}=f64_to_u64(d{reg});").ok()?;
    }
    for slot in 0..ctx.cse.num_slots {
        writeln!(s, "        _cse_hdr_{slot}=0;").ok()?;
    }
    writeln!(s, "    }}\nstop_rows_{top}: ;\n    }}").ok()?;
    Some(s)
}
