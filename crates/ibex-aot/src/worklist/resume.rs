//! @ref LLP 0037.000#68 — re-enter through the real loop header after observable calls.
use super::*;

// A checkpoint here needs just the array and fuel. Prove that every other
// live input comes from unchanged arguments or the original closure.
pub(super) fn header(plan: &Plan<'_>, f: &FuncAnalysis, stack: u8) -> Option<usize> {
    if plan.records.is_some() {
        return None;
    }
    // @ref LLP 0007.014#2.4 — a wide closure may reload captures at
    // each use. In that case none of them needs an entry register.
    let (prefix, rest) = match f.insts.first()?.op {
        GetUpvals { dst, count, .. } => (dst..dst.checked_add(count)?, &f.insts[1..]),
        _ if !plan.specialize_cases => return None,
        GetUpval { dst, .. } => (dst..dst.checked_add(1)?, &f.insts[1..]),
        _ => (0..0, f.insts.as_slice()),
    };
    let [alloc, init, top, body @ ..] = rest else {
        return None;
    };
    if !matches!(alloc.op, NewArray{dst,..} if dst==stack)
        || !matches!(init.op, ArrayPush{arr,..} if arr==stack)
        || !matches!(top.op, GetLength{obj,..} if obj==stack)
        || !f.label_pcs.contains(&top.pc)
    {
        return None;
    }
    let mut fixed = crate::analyze::RegSet::EMPTY;
    for r in 0..f.meta.num_params {
        fixed.insert(r.try_into().ok()?);
    }
    for r in prefix {
        if fixed.contains(r) {
            return None;
        }
        fixed.insert(r);
    }
    if fixed.contains(stack) {
        return None;
    }
    fixed.insert(stack);
    if !f.live_in_at_pc(top.pc).iter().all(|r| fixed.contains(r)) {
        return None;
    }
    let mut callback = false;
    let mut latch = false;
    for inst in std::iter::once(top).chain(body) {
        if op_use_def(inst.op, f.meta.num_regs)
            .1
            .iter()
            .any(|r| fixed.contains(r))
            || matches!(inst.op, IterNext { .. } | ArrayPush { .. })
        {
            return None;
        }
        if let Some(pc) = inst.op.jump_target() {
            if pc < top.pc {
                return None;
            }
            latch |= pc == top.pc;
        }
        // Keep full worklist virtualization for pure trees. A method on a
        // callback's own data is an observation point that often prevents it.
        if let Call1 { callee, .. } = inst.op
            && u16::from(callee) < f.meta.num_params
        {
            for id in plan.fb.targets(f, inst) {
                if let Some(Some(g)) = plan.functions.get(id as usize) {
                    callback |= g.insts.iter().any(|i| {
                        matches!(i.op, CallProp0 { .. } | CallProp1 { .. } | CallProp2 { .. })
                    });
                }
            }
        }
    }
    (callback && latch).then_some(top.pc)
}

pub(super) fn hook(id: u32, stack: u8, args: &str) -> String {
    format!(
        "    if (wl_epoch == vm->proto_mutation_epoch) {{ uint32_t used=0;
        wl_run_{id}(vm, fp, budget, {args}, r{stack}, &used);
        if (used) {{ budget -= used; }} }}\n"
    )
}

pub(super) fn begin(stack: u8, journal: bool) -> String {
    let storage = if journal {
        String::new()
    } else {
        format!("uint32_t packed[{MAX_WORK}];")
    };
    format!(
        r#"
    WL_REQUIRE(WL_TAG(arr,PTAG_OBJECT));
    uint8_t *array = cage + (uint32_t)arr;
    uint32_t meta=rd_u32(array), st=rd_u32(array+OFF_ARR_STORAGE);
    WL_REQUIRE((meta & (255u|FLAG_ARRAY_HAS_INDEX_PROPS|FLAG_FROZEN))==CELL_ARRAY &&
        (meta>>16)==1 && st && rd_u32(array+OFF_ARR_PROTO)==vm->array_proto && !rd_u32(array+OFF_ARR_PROPS));
    uint8_t *store=cage+st;
    uint32_t cap=rd_u32(store+OFF_HDR_EXTRA);
    n=rd_u32(array+OFF_HDR_EXTRA);
    WL_REQUIRE(n && n<={MAX_WORK} && n==rd_u32(store+OFF_SVA_LEN) && n<=cap);
    uint32_t prefix=n;
    uint8_t *items=store+OFF_SVA_SLOTS;
    {storage}
    v{stack}=arr;
"#
    )
}

// One pass over the touched suffix. The original list is unchanged until
// every new value has a representation that requires no allocation.
pub(super) const COMMIT: &str = r#"
    if (fuel != remain) {
        WL_REQUIRE(n<=cap);
        for(uint32_t z=prefix; z<n; z++)
            WL_REQUIRE(pack_sv_noalloc(pending[z], &packed[z]) && packed[z]!=SV_EMPTY);
        for(uint32_t z=prefix; z<n; z++) {
            memcpy(items+4*z,packed+z,4);
            check_write_barrier(vm,cage,st,packed[z]);
        }
        for(uint32_t z=n; z<rd_u32(array+OFF_HDR_EXTRA); z++) {
            uint32_t sv=SV_EMPTY;
            memcpy(items+4*z,&sv,4);
        }
        memcpy(array+OFF_HDR_EXTRA,&n,4);
        memcpy(store+OFF_SVA_LEN,&n,4);
        prefix=n;
        *used=fuel-remain;
        if (!n) return 0;
    }
"#;

pub(super) fn pop(dst: u8, journal: bool) -> String {
    let save = if journal {
        format!(
            r#"
        if(n<journal->low && n>=journal->prefix) {{
            uint32_t distance=journal->n-n;
            WL_REQUIRE(distance<=2);
            journal->saved[distance-1]=v{dst};
            journal->low=n;
        }}"#
        )
    } else {
        String::new()
    };
    format!(
        r#"WL_REQUIRE(n);
    if (--n < prefix) {{
        prefix=n;
        uint32_t sv=rd_u32(items+4*n);
        WL_REQUIRE(sv!=SV_EMPTY);
        v{dst}=unpack_sv(cage,sv);
    }} else {{v{dst}=pending[n];{save}}}"#
    )
}

// @ref LLP 0037.000#172 — within a read-only attempt the array
// cannot be observed. Keep the suffix private until recovery. Each pop
// can preserve one old value before the next push reuses its slot.
pub(super) const SEAL: &str = r#"
    if (fuel != remain) {
        WL_REQUIRE(n<=cap);
        journal->n=n;
        journal->prefix=prefix;
        journal->low=n;
        journal->spent=fuel-remain;
        if (!n) return 0;
    }
"#;

pub(super) const JOURNAL: &str = r#"
#ifndef IBEX_AOT_WORKLIST_JOURNAL
#define IBEX_AOT_WORKLIST_JOURNAL
typedef struct {
    uint64_t *pending;
    uint64_t saved[2];
    uint32_t n, low, prefix, spent;
} WlJournal;
/* Cage references always pack without allocation. Recheck the live
 * suffix as a whole before publishing any slot. */
static inline int wl_stage(uint64_t v) {
    uint32_t sv;
    return v>=PTAG_STRING || (pack_sv_noalloc(v,&sv) && sv!=SV_EMPTY);
}
#endif
"#;

pub(super) fn finish(id: u32) -> String {
    format!(
        r#"
static __attribute__((noinline)) uint32_t wl_run_{id}(VmState *vm, CallFrame *fp, uint32_t fuel, const uint64_t *args, uint64_t arr, uint32_t *used) {{
    uint64_t pending[{MAX_WORK}];
    WlJournal saved={{.pending=pending}};
    wl_attempt_{id}(vm,fp,fuel,args,arr,&saved);
    if(!saved.spent) return 0;
    uint8_t *cage=vm->cage_base;
    uint8_t *array=cage+(uint32_t)arr;
    uint32_t st=rd_u32(array+OFF_ARR_STORAGE);
    uint8_t *store=cage+st, *items=store+OFF_SVA_SLOTS;
    uint32_t n=saved.n;
    for(uint32_t z=saved.low;z<n;z++) pending[z]=saved.saved[n-1-z];
    uint32_t packed[{MAX_WORK}];
    for(uint32_t z=saved.prefix;z<n;z++)
        WL_REQUIRE(pack_sv_noalloc(pending[z],&packed[z]) && packed[z]!=SV_EMPTY);
    for(uint32_t z=saved.prefix;z<n;z++) {{
        memcpy(items+4*z,packed+z,4);
        check_write_barrier(vm,cage,st,packed[z]);
    }}
    for(uint32_t z=n;z<rd_u32(array+OFF_HDR_EXTRA);z++) {{
        uint32_t sv=SV_EMPTY;
        memcpy(items+4*z,&sv,4);
    }}
    memcpy(array+OFF_HDR_EXTRA,&n,4);
    memcpy(store+OFF_SVA_LEN,&n,4);
    *used=saved.spent;
    return 0;
}}
"#
    )
}
