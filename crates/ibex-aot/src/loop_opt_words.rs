//! Nonnegative integer arithmetic in dense affine loops. JS shifts use
//! signed 32-bit operands, so even the intermediate values must fit.
//! @ref LLP 0004#settled-decisions-post-blind-panel — exact range proofs and restart before a store
use super::Loop;
use crate::analyze::{DecodedOp::*, RegSet};
use std::fmt::Write;

#[path = "loop_opt_product.rs"]
pub(super) mod product;

const SMI_MAX: u64 = (1 << 28) - 1;
const CARRY_MAX: u64 = (1 << 30) - 1;

// Try successively narrower invariant inputs. A bound for the carried
// values must be inductive. Index registers are intentionally unknown:
// the enclosing loop already proved the addresses and recovers cursors.
pub(super) fn emit(out: &mut String, plan: &Loop<'_>, cursors: RegSet, saved: RegSet) -> bool {
    if !plan
        .body
        .iter()
        .any(|i| matches!(i.op, ShrI8 { .. } | UShrI8 { .. }))
        || !plan
            .body
            .iter()
            .any(|i| matches!(i.op, Mul { .. } | MulN { .. }))
        || !matches!(plan.body.last().map(|i| i.op), Some(PutByVal { .. }))
    {
        return false;
    }
    let mut inputs = plan.inputs.difference(cursors);
    inputs.remove(plan.counter);
    for bits in (8..=16).rev() {
        if let Some(code) = generate(plan, inputs, saved, (1 << bits) - 1) {
            out.push_str(&code);
            return true;
        }
    }
    false
}

pub(super) fn generate(plan: &Loop<'_>, inputs: RegSet, saved: RegSet, limit: u64) -> Option<String> {
    let mut max = [None; 256];
    let mut out = String::from("        do { /* bounded integer arithmetic */\n");
    for r in inputs.union(plan.written).iter() {
        if inputs.contains(r) {
            let bound = if saved.contains(r) { CARRY_MAX } else { limit };
            max[r as usize] = Some(bound);
            writeln!(
                out,
                "            if (!(r{r} <= f64_to_u64({bound}.0) && trunc(_d{r}) == _d{r})) break;
            uint32_t _u{r} = (uint32_t)_d{r};"
            )
            .ok()?;
        } else {
            writeln!(out, "            uint32_t _u{r};").ok()?;
        }
    }
    let loop_start = out.len();
    out.push_str("            for (; _i < _count; ++_i) {\n");
    let mut arithmetic = String::new();
    let mut loads = std::collections::BTreeMap::new();
    for inst in plan.body {
        let at = inst.pc;
        let bound = |r: u8| max[r as usize];
        let (dst, upper, expr) = match inst.op {
            GetByVal { obj, dst, .. } => {
                // Repeated reads at the same address are identical until
                // the single final store, even with aliased arguments.
                let first = *loads.entry(plan.accesses[&at]).or_insert(at);
                if first == at {
                    writeln!(
                        out,
                        "                uint64_t _bits{at};
                __builtin_memcpy(&_bits{at}, _data{obj} + ((size_t)_key{at} + _i) * 8u, 8);
                double _x{at} = u64_to_f64(_bits{at});
                if (!(_bits{at} <= f64_to_u64({SMI_MAX}.0) && trunc(_x{at}) == _x{at})) break;
                uint32_t _v{at} = (uint32_t)_x{at};"
                    )
                    .ok()?;
                }
                writeln!(arithmetic, "                _u{dst} = _v{first};").ok()?;
                max[dst as usize] = Some(SMI_MAX);
                continue;
            }
            PutByVal { obj, val, .. } if at == plan.body.last()?.pc => {
                bound(val)?;
                // Delay pure arithmetic until every load has passed its guard.
                if let Some(joined) = product::fuse(plan, inputs, saved) {
                    if loads.len() == 2 {
                        let group = group_four(plan, &loads, &joined, val, saved.iter().next()?)?;
                        out.insert_str(loop_start, &group);
                    }
                    out.push_str(&joined);
                } else {
                    out.push_str(&arithmetic);
                }
                writeln!(out,"                {{ double value = (double)_u{val}; __builtin_memcpy(_data{obj} + ((size_t)_key{at} + _i) * 8u, &value, 8); }}").ok()?;
                continue;
            }
            LoadZero(dst) => (dst, 0, "0u".to_owned()),
            LoadI32 { dst, imm } if imm >= 0 => (dst, imm as u64, format!("{imm}u")),
            LoadI8 { dst, imm } if imm >= 0 => (dst, imm as u64, format!("{imm}u")),
            Mov { dst, src }
            | IncDec {
                dst,
                old: src,
                delta: 0,
            } => {
                let Some(v) = bound(src) else {
                    max[dst as usize] = None;
                    continue;
                };
                (dst, v, format!("_u{src}"))
            }
            IncDec {
                dst,
                old: src,
                delta: imm,
            }
            | AddI8N { dst, src, imm }
                if imm >= 0 =>
            {
                let Some(v) = bound(src) else {
                    max[dst as usize] = None;
                    continue;
                };
                (dst, v + imm as u64, format!("_u{src} + {imm}u"))
            }
            BitAndU16N { dst, src, imm } => (
                dst,
                bound(src)?.min(u64::from(imm)),
                format!("_u{src} & {imm}u"),
            ),
            BitAnd { dst, a, b } => (dst, bound(a)?.min(bound(b)?), format!("_u{a} & _u{b}")),
            ShrI8 { dst, src, imm } | UShrI8 { dst, src, imm } if imm < 32 => {
                (dst, bound(src)? >> imm, format!("_u{src} >> {imm}u"))
            }
            ShlI8 { dst, src, imm } if imm < 32 => {
                (dst, bound(src)? << imm, format!("_u{src} << {imm}u"))
            }
            Add { dst, a, b } | AddN { dst, a, b } => {
                (dst, bound(a)? + bound(b)?, format!("_u{a} + _u{b}"))
            }
            Mul { dst, a, b } | MulN { dst, a, b } => {
                (dst, bound(a)? * bound(b)?, format!("_u{a} * _u{b}"))
            }
            _ => return None,
        };
        if upper > i32::MAX as u64 {
            return None;
        }
        max[dst as usize] = Some(upper);
        writeln!(arithmetic, "                _u{dst} = {expr};").ok()?;
    }
    for r in saved.iter() {
        if max[r as usize]? > CARRY_MAX {
            return None;
        }
        writeln!(out, "                _last{r} = (double)_u{r};").ok()?;
    }
    out.push_str("            }\n        } while (0);\n");
    Some(out)
}

// Convert two streams four lanes at a time, keeping the carry chain scalar.
// A store one to three slots ahead of a load would feed a later lane.
// Start the scalar loop at the first uncommitted group on any miss.
fn group_four(
    plan: &Loop<'_>,
    loads: &std::collections::BTreeMap<(u8, u8, i32), usize>,
    joined: &str,
    val: u8,
    carry: u8,
) -> Option<String> {
    let store = plan.body.last()?.pc;
    let (obj, _, _) = plan.accesses[&store];
    let mut out = String::from("#ifdef IBEX_WORD_NEON\n            if (1");
    for (&(src, _, _), &pc) in loads {
        if plan.accesses[&pc] == plan.accesses[&store] {
            continue;
        }
        out.push_str(" && (");
        if src != obj {
            write!(out, "_data{src} != _data{obj} || ").ok()?;
        }
        write!(
            out,
            "_key{pc} >= _key{store} || _key{store} - _key{pc} >= 4)"
        )
        .ok()?;
    }
    out.push_str(
        ") {
                for (; _count - _i >= 4u; _i += 4u) {
                    uint64x2_t _bad = vdupq_n_u64(0);\n",
    );
    for (&(src, _, _), &pc) in loads {
        writeln!(out,"                    uint32_t _lane{pc}[4];
                    for (unsigned _j = 0; _j < 4; _j += 2) {{
                        float64x2_t x;
                        memcpy(&x, _data{src} + ((size_t)_key{pc} + _i + _j) * 8u, 16);
                        uint64x2_t bits = vreinterpretq_u64_f64(x);
                        uint64x2_t n = vcvtq_u64_f64(x);
                        _bad = vorrq_u64(_bad, vcgtq_u64(bits, vdupq_n_u64(f64_to_u64({SMI_MAX}.0))));
                        _bad = vorrq_u64(_bad, veorq_u64(bits, vreinterpretq_u64_f64(vcvtq_f64_u64(n))));
                        vst1_u32(_lane{pc} + _j, vmovn_u64(n));
                    }}").ok()?;
    }
    out.push_str(
        "                    if (vmaxvq_u32(vreinterpretq_u32_u64(_bad))) break;
                    for (unsigned _j = 0; _j < 4; ++_j) {\n",
    );
    for pc in loads.values() {
        writeln!(
            out,
            "                        uint32_t _v{pc} = _lane{pc}[_j];"
        )
        .ok()?;
    }
    out.push_str(joined);
    writeln!(
        out,
        "                        double value = (double)_u{val};
                        memcpy(_data{obj} + ((size_t)_key{store} + _i + _j) * 8u, &value, 8);
                    }}
                    _last{carry} = (double)_u{carry};
                }}
            }}
#endif"
    )
    .ok()?;
    Some(out)
}
