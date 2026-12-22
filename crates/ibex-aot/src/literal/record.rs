//! @ref LLP 0037.000#74 — keep a fresh literal virtual until a read can observe JavaScript.
use crate::analyze::{DecodedOp::*, FuncAnalysis};
use crate::emit::EmitCtx;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

struct Record {
    end: usize,
    count: usize,
}

fn plan(f: &FuncAnalysis, index: usize, dst: u8) -> Option<Record> {
    let mut end = index + 1;
    let mut count = 0;
    let mut reads = 0;
    let insts = &f.insts;
    while count < 32 {
        let inst = insts.get(end)?;
        if f.label_pcs.contains(&inst.pc) {
            break;
        }
        let load = matches!(inst.op, GetById { dst: d, obj, .. } if d != dst && obj != dst);
        let next = insts.get(end + usize::from(load))?;
        let PutOwnBySlot { obj, slot, val } = next.op else {
            break;
        };
        if obj != dst || val == dst || usize::from(slot) != count || f.label_pcs.contains(&next.pc)
        {
            break;
        }
        if load {
            reads += 1;
            end += 1;
        }
        count += 1;
        end += 1;
    }
    // Pure consecutive stores already have the simpler prefix emitter.
    (reads > 0 && count >= 4 && end < insts.len() && crate::emit::loop_fast::distinct_sites(f))
        .then_some(Record { end, count })
}

fn publish(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    dst: u8,
    values: &BTreeMap<u8, usize>,
    count: usize,
    tid: u16,
    target: &str,
) {
    let _ = writeln!(
        out,
        "        if (!inline_new_object_buf_prefix(vm,cage,{tid}u,fields,{count}u,&record)) break;"
    );
    for (reg, i) in values {
        let _ = writeln!(out, "        r{reg}=read_{i};");
    }
    let _ = writeln!(out, "        r{dst}=record;");
    // The skipped baseline loads could have initialized a shared header.
    ctx.reset_after_region(out);
    let _ = writeln!(out, "        goto {target};");
}

pub(super) fn emit(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    index: usize,
    resumes: &mut BTreeSet<usize>,
) -> Option<usize> {
    let f = ctx.fa;
    let NewObjectWithBuffer { dst, tid } = f.insts[index].op else {
        return None;
    };
    if f.has_loops || ctx.frame_backed {
        return None;
    }
    let Record { end, count } = plan(f, index, dst)?;
    let mut values = BTreeMap::new();
    let _ = writeln!(
        out,
        "    do {{ /* virtual record */
      if (vm->gc_stress) break;
      uint32_t fields[{count}]; uint64_t record;"
    );
    let mut filled = 0;
    for i in index + 1..end {
        match f.insts[i].op {
            GetById {
                dst: d,
                obj,
                atom,
                ic,
            } => {
                let src = values
                    .get(&obj)
                    .map_or_else(|| format!("r{obj}"), |i| format!("read_{i}"));
                let _ = writeln!(
                    out,
                    "      uint64_t read_{i};
      if (ibex_aot_compact_get_by_id(vm,cage,{src},{atom}u,&ics[{ic}],&read_{i})!=1) {{"
                );
                if filled == 0 {
                    out.push_str("        break;\n");
                } else {
                    // Preserve the values computed before the getter. The ordinary
                    // instruction publishes roots, enters the getter and handles
                    // exceptions or suspension at precisely the original PC.
                    publish(
                        out,
                        ctx,
                        dst,
                        &values,
                        filled,
                        tid,
                        &format!("restore_record_{i}"),
                    );
                    resumes.insert(i);
                }
                out.push_str("      }\n");
                values.insert(d, i);
            }
            PutOwnBySlot { val, .. } => {
                let v = values
                    .get(&val)
                    .map_or_else(|| format!("r{val}"), |i| format!("read_{i}"));
                let _ = writeln!(
                    out,
                    "      if (!pack_sv_noalloc({v},&fields[{filled}])) break;"
                );
                filled += 1;
            }
            _ => unreachable!(),
        }
    }
    publish(
        out,
        ctx,
        dst,
        &values,
        count,
        tid,
        &format!("literal_end_{}", f.insts[end].pc),
    );
    out.push_str("    } while (0);\n");
    Some(end)
}
