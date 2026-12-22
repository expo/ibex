//! @ref LLP 0037.000#105 — remember one verified decision within a pure traversal.
use super::*;

pub(super) struct Group {
    pub blocked: usize,
    pub first: usize,
    pub end: usize,
    pub before: String,
    pub after: String,
}

// A classifier, optional visitor and the selected strict edge make one
// transition. Observe only paths where no intermediate value escapes.
pub(super) fn build(
    f: &FuncAnalysis,
    start: usize,
    end: usize,
    records: Option<&records::Records>,
    blocked: usize,
    segmented: bool,
) -> Option<Group> {
    let ops = &f.insts;
    let JStrictEq { a: key, b: tmp, .. } = ops[start + 1].op else {
        return None;
    };
    let last = start.checked_sub(1)?;
    let (first, secondary, load, save) = if matches!(ops[last].op,Call1{dst,..} if dst==key) {
        (
            last,
            "ETAG_UNDEFINED".to_owned(),
            String::new(),
            "ETAG_UNDEFINED".to_owned(),
        )
    } else {
        let entry = start.checked_sub(7)?;
        let tail = &ops[entry..start];
        let JNullish {
            cond: cb,
            target: missing,
        } = tail[0].op
        else {
            return None;
        };
        let Call1 { callee, dst, a0 } = tail[1].op else {
            return None;
        };
        if cb != callee
            || missing != tail[3].pc
            || [cb, dst, a0].contains(&key)
            || !matches!(tail[2].op,Jmp{target} if target==tail[5].pc)
            || !matches!(tail[3].op,LoadUndef(r) if r==dst)
            || !matches!(tail[4].op,Jmp{target} if target==ops[start].pc)
            || !matches!(tail[5].op,LoadFalse(r) if r==tmp)
            || !matches!(tail[6].op,JStrictEq{a,b,..} if a==dst&&b==tmp)
            || dst == tmp
        {
            return None;
        }
        let gate = (0..entry)
            .rev()
            .find(|&i| matches!(ops[i].op,JTrue{cond,target} if cond==key&&target==tail[0].pc))?;
        let first = gate.checked_sub(1)?;
        if !matches!(ops[first].op,Call1{dst,a0:item,..} if dst==key&&item==a0)
            || !matches!(ops[entry - 1].op, Throw(_))
            || ops[gate + 1..entry]
                .iter()
                .any(|x| x.op.jump_target().is_some())
        {
            return None;
        }
        // The only side entries to these labels are the branches above.
        if ops.iter().enumerate().any(|(i, x)| {
            x.op.jump_target().is_some_and(|t| {
                t > ops[first].pc && t < ops[start].pc && i != gate && i != entry && i != entry + 2
            })
        }) {
            return None;
        }
        (
            first,
            format!("v{cb}"),
            format!("v{dst}=hit->visitor;"),
            format!("v{dst}"),
        )
    };
    let Call1 { callee, a0, dst } = ops[first].op else {
        return None;
    };
    if key != dst
        || key == a0
        || records.is_some_and(|r| {
            ops[first..start].iter().any(|i| {
                r.sites.contains_key(&i.pc)
                    || r.lazy.is_some_and(|z| {
                        let (u, d) = op_use_def(i.op, f.meta.num_regs);
                        u.contains(z) || d.contains(z)
                    })
            })
        })
    {
        return None;
    }
    let different = if segmented {
        format!("v{a0}!=last->avoid && ")
    } else {
        String::new()
    };
    let mut before = format!(
        r#"
    uint64_t saved_fn=v{callee}, saved_visitor={secondary};
    uint32_t cls=wl_discriminate(vm,v{a0}), initial=*left;
    WlDecision *hit=choices+cls;
    if({different}cls<WL_CLASSES && hit->branch && saved_fn==hit->first && saved_visitor==hit->second){{
        WL_REQUIRE(*left>hit->ticks); *left-=hit->ticks;
        v{key}=hit->answer;{load}
        switch(hit->branch){{
"#
    );
    let mut after = format!(
        r#"
    if({different}cls<WL_CLASSES && !bindings[{blocked}] && WL_TAG(v{key},PTAG_STRING)){{
        *hit=(WlDecision){{.first=saved_fn,.second=saved_visitor,.answer=v{key},.visitor={save},.ticks=initial-*left}};
"#
    );
    for (j, pair) in ops[start..end].as_chunks::<2>().0.iter().enumerate() {
        let JStrictEq { target, .. } = pair[1].op else {
            return None;
        };
        let pc = pair[0].pc;
        let arm = j + 1;
        writeln!(
            before,
            "        case {arm}:v{tmp}=stable_{pc};goto wl_{target};"
        )
        .unwrap();
        writeln!(after,"        v{tmp}=stable_{pc}; WL_REQUIRE(!WL_TAG(v{tmp},PTAG_BIGINT)); if(wl_eq(vm,v{key},v{tmp})){{hit->branch={arm}; goto wl_{target};}}").unwrap();
    }
    before.push_str("        default: return 0;\n        }\n    }\n");
    writeln!(before, "    bindings[{blocked}]=0;").unwrap();
    after.push_str("    }\n");
    Some(Group {
        blocked,
        first,
        end: last,
        before,
        after,
    })
}

// Before two inputs can share a decision, account for every direct use
// of the varying argument. A nested call takes part in the same proof.
// Copies, comparisons and returns of that argument disable reuse on the
// path that executes them. Writes to r0 leave this test conservative.
pub(super) fn write_guest(
    s: &mut String,
    text: String,
    i: &Inst,
    regs: u16,
    view: &ibex_bc::ModuleView<'_>,
    slot: usize,
) {
    if op_use_def(i.op, regs).0.contains(0) {
        match i.op {
            JTrue { .. }
            | JFalse { .. }
            | JTypeOf { .. }
            | JNullish { .. }
            | JNotNullish { .. }
            | RequireObject { .. } => (),
            Call1 { a0: 0, callee, .. } if callee != 0 => (),
            // Only fixed, non-index names. Successful reads in the worklist
            // see the same prototype data on each admitted array or string.
            GetById { obj: 0, atom, .. }
                if view.string_entry(atom.into()).is_some_and(|s| {
                    !s.is_two_byte
                        && s.raw != b"length"
                        && s.raw.first().is_some_and(u8::is_ascii_alphabetic)
                }) => {}
            CallProp1 { a0: 0, obj, ic, .. } if obj != 0 => {
                writeln!(
                    s,
                    "    {text}\n    if(last->pred[{}].id!=BID_ARRAY_IS_ARRAY) bindings[{slot}]=1;",
                    ic % 4
                )
                .unwrap();
                return;
            }
            _ => writeln!(s, "    bindings[{slot}]=1;").unwrap(),
        }
    }
    writeln!(s, "    {text}").unwrap();
}
