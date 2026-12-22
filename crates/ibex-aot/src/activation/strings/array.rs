//! @ref LLP 0037.000#101 — materialize a private array once, just before publication.
//!
//! A short, straight-line initializer. Each instruction result has a
//! distinct name, so overwriting a guest register cannot change a saved
//! argument or an earlier element. Only ArrayPush may see the new array.
use crate::analyze::{DecodedOp::*, op_use_def};
use crate::emit::EmitCtx;
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Default)]
struct Builder {
    values: BTreeMap<u8, usize>,
    checks: String,
    lookup: Option<(String, String)>,
    slice: Option<Slice>,
    count: u32,
}

struct Slice {
    result: usize,
    method: String,
    text: String,
    args: [String; 2],
    slot: Option<u32>,
}

pub(super) fn build(ctx: &EmitCtx<'_>, first: usize) -> Option<(usize, String)> {
    let f = ctx.fa;
    let NewArray { dst: array, cap } = f.insts[first].op else {
        return None;
    };
    // A first string push creates a four-slot SmallValue array. Bound
    // speculative code to a single short initializer with at most one call.
    if !(2..=4).contains(&cap) {
        return None;
    }
    let mut b = Builder::default();
    for i in first + 1..(first + 19).min(f.insts.len()) {
        if let ArrayPush { arr, val } = f.insts[i].op {
            if arr != array || val == array {
                return None;
            }
            b.push(val)?;
            if b.count == u32::from(cap) {
                // The next, ordinary StoreCell handles publication,
                // including its generational write barrier.
                if !matches!(f.insts.get(i+1)?.op, StoreCell{val,..} if val==array)
                    || b.lookup.is_some()
                {
                    return None;
                }
                return Some((i + 1, b.commit(ctx, i, array)?));
            }
        } else {
            b.step(ctx, i, array)?;
        }
    }
    None
}

impl Builder {
    fn value(&self, r: u8) -> String {
        self.values
            .get(&r)
            .map_or_else(|| format!("r{r}"), |i| format!("t{i}"))
    }

    fn pending(&self, r: u8) -> bool {
        self.slice
            .as_ref()
            .is_some_and(|s| self.values.get(&r) == Some(&s.result))
    }

    fn push(&mut self, r: u8) -> Option<()> {
        let k = self.count;
        if self.pending(r) {
            let slice = self.slice.as_mut()?;
            if k == 0 || slice.slot.replace(k).is_some() {
                return None;
            }
        } else {
            let value = self.value(r);
            if k == 0 {
                writeln!(
                    self.checks,
                    "        if (({value}&PTAG_MASK)!=PTAG_STRING) break;"
                )
                .ok()?;
            }
            writeln!(
                self.checks,
                "        if (!pack_sv_noalloc({value},items+{k}) || items[{k}]==SV_EMPTY) break;"
            )
            .ok()?;
        }
        self.count += 1;
        Some(())
    }

    fn step(&mut self, ctx: &EmitCtx<'_>, i: usize, array: u8) -> Option<()> {
        let op = ctx.fa.insts[i].op;
        let (uses, defs) = op_use_def(op, ctx.fa.meta.num_regs);
        if uses.contains(array) || defs.contains(array) || uses.iter().any(|r| self.pending(r)) {
            return None;
        }
        let dst = match op {
            LoadCell { dst, cell } => {
                let cell = self.value(cell);
                writeln!(self.checks,"        uint64_t t{i}=unpack_sv(cage,rd_u32(cage+(uint32_t){cell}+OFF_UPVAL_VALUE));").ok()?;
                dst
            }
            LoadStr { dst, sid } => {
                writeln!(
                    self.checks,
                    "        uint32_t s{i}=vm->mod_strings[{sid}u]; if (!s{i}) break;
        uint64_t t{i}=PTAG_STRING|s{i};"
                )
                .ok()?;
                dst
            }
            LoadI8 { dst, imm } => {
                writeln!(
                    self.checks,
                    "        uint64_t t{i}=f64_to_u64((double)({imm}));"
                )
                .ok()?;
                dst
            }
            AddI8N { dst, src, imm } => {
                let a = self.value(src);
                writeln!(
                    self.checks,
                    "        if ({a}>=FIRST_TAG_BITS) break;
        uint64_t t{i}=f64_to_u64(u64_to_f64({a})+(double)({imm}));"
                )
                .ok()?;
                dst
            }
            Add { dst, a, b } => {
                let (a, b) = (self.value(a), self.value(b));
                writeln!(
                    self.checks,
                    "        if ({a}>=FIRST_TAG_BITS || {b}>=FIRST_TAG_BITS) break;
        uint64_t t{i}=f64_to_u64(u64_to_f64({a})+u64_to_f64({b}));"
                )
                .ok()?;
                dst
            }
            GetById { dst, obj, atom, ic } => {
                if !super::named(ctx, atom, b"slice")
                    || self.lookup.is_some()
                    || self.slice.is_some()
                {
                    return None;
                }
                let text = self.value(obj);
                writeln!(
                    self.checks,
                    "        uint64_t t{i};
        if (!sr_method(vm,ics+{ic},{text},BID_STRING_SLICE,&t{i})) break;"
                )
                .ok()?;
                self.lookup = Some((format!("t{i}"), text));
                dst
            }
            CallThis2 {
                dst,
                callee,
                this_r,
                a0,
                a1,
            } => {
                let (method, text) = self.lookup.take()?;
                if self.value(callee) != method || self.value(this_r) != text {
                    return None;
                }
                let (a, b) = (self.value(a0), self.value(a1));
                writeln!(
                    self.checks,
                    "        if ({a}>=FIRST_TAG_BITS || {b}>=FIRST_TAG_BITS) break;"
                )
                .ok()?;
                self.slice = Some(Slice {
                    result: i,
                    method,
                    text,
                    args: [a, b],
                    slot: None,
                });
                dst
            }
            _ => return None,
        };
        self.values.insert(dst, i);
        Some(())
    }

    fn commit(self, ctx: &EmitCtx<'_>, last: usize, array: u8) -> Option<String> {
        let mut out = format!(
            "        uint32_t items[4]={{SV_EMPTY,SV_EMPTY,SV_EMPTY,SV_EMPTY}};
        uint32_t off=vm->nursery_ptr;
        if (vm->gc_stress || (uint64_t)off+32u+SIZE_ARRAY_CELL>vm->nursery_end) break;
{}        vm->nursery_ptr=off+32u+SIZE_ARRAY_CELL;",
            self.checks
        );
        // All other checks precede this single non-collecting call.
        // It accepts only an unbound intrinsic with primitive operands.
        // On miss it leaves the heap unchanged. Return the private reserve.
        if let Some(Slice {
            result: i,
            method,
            text,
            args: [a, b],
            slot,
        }) = self.slice
        {
            let k = slot?;
            write!(
                out,
                "
        uint64_t t{i}, args[2]={{{a},{b}}};
        if (!ibex_try_call_native_or_cap_fast(vm,cage,{method},{text},args,2u,&t{i})) {{
            vm->nursery_ptr=off;
            break;
        }}
        items[{k}]=(uint32_t)t{i}|STAG_STRING;"
            )
            .ok()?;
        }
        write!(
            out,
            "\n        r{array}=sr_array(vm,off,{}u,items);",
            self.count
        )
        .ok()?;
        for (dst, i) in self.values {
            if ctx.fa.live_after[last].contains(dst) {
                write!(out, "\n        r{dst}=t{i};").ok()?;
            }
        }
        Some(out)
    }
}
