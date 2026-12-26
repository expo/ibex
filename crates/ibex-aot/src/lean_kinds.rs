//! What each name of a function in the compact convention can hold, as far as its instructions tell.
//!
//! @ref LLP 0024#248-known-kinds — what the kinds save
use super::Webs;
use crate::PreparedModule;
use crate::analyze::{DecodedOp as Op, FuncAnalysis};
use std::collections::BTreeMap;

pub(super) const UNDEFINED: u8 = 1;
pub(super) const NULL: u8 = 2;
pub(super) const BOOL: u8 = 4;
pub(super) const OBJECT: u8 = 8;
/// Whole numbers from -2^28 to 2^28 - 1, which have one form.
pub(super) const SMALL: u8 = 16;
pub(super) const STRING: u8 = 32;
/// Symbols, BigInts and what no program sees.
pub(super) const OTHER: u8 = 64;
/// Any other number.
pub(super) const WIDE: u8 = 128;
pub(super) const NUMBER: u8 = SMALL | WIDE;
pub(super) const ANY: u8 = 255;

/// Can values of these kinds equal each other with other bits, or differ with the same ones?
pub(super) fn is_deep(a: u8, b: u8) -> bool { a & b & (STRING | OTHER) != 0 || (a & WIDE != 0 && b & NUMBER != 0) || (b & WIDE != 0 && a & NUMBER != 0) }
pub(super) fn of_int(n: i32) -> u8 { if (-(1 << 28)..1 << 28).contains(&n) { SMALL } else { WIDE } }

/// The kinds of each name, given what the functions in `rets` return and which one a call surely reaches.
pub(super) fn infer(fa: &FuncAnalysis, webs: &Webs, rets: &BTreeMap<u32, u8>, sure: &dyn Fn(usize) -> Option<u32>) -> Vec<u8> {
    let mut kinds: Vec<u8> = webs.defs.iter().map(|defs| if defs.contains(&usize::MAX) { ANY } else { 0 }).collect();
    let targets: BTreeMap<usize, u32> = fa.insts.iter().enumerate().filter_map(|(i, inst)| Some((i, sure(webs.input[i][&callee(inst.op)?])?))).collect();
    loop {
        let mut changed = false;
        for (i, inst) in fa.insts.iter().enumerate() {
            let of = |r: u8| webs.input[i].get(&r).map_or(ANY, |&web| kinds[web]);
            let masks = |r: u8| webs.input[i].get(&r).and_then(|&web| constant(fa, webs, web)).is_some_and(|n| (0..1 << 28).contains(&n));
            let kind = targets.get(&i).map_or_else(|| result(inst.op, &of, &masks), |f| rets.get(f).copied().unwrap_or(ANY));
            for &web in webs.output[i].values() {
                changed |= kinds[web] | kind != kinds[web];
                kinds[web] |= kind;
            }
            if let Op::IterNext { dst, .. } = inst.op { kinds[webs.input[i][&dst]] = ANY; }
        }
        if !changed { return kinds; }
    }
}

/// The integer that `web` always holds.
pub(super) fn constant(fa: &FuncAnalysis, webs: &Webs, web: usize) -> Option<i32> {
    let &[d] = webs.defs[web].as_slice() else { return None };
    match fa.insts.get(d)?.op { Op::LoadZero(_) => Some(0), Op::LoadI8 { imm, .. } => Some(imm.into()), Op::LoadI32 { imm, .. } => Some(imm), _ => None }
}

/// All that a bitwise operator reads of a constant in `web`, when a SmallInt says as much.
pub(super) fn bits(prep: &PreparedModule<'_>, fa: &FuncAnalysis, webs: &Webs, web: usize) -> Option<i32> {
    let &[d] = webs.defs[web].as_slice() else { return None };
    let n = if let Op::LoadConstF64 { idx, .. } = fa.insts.get(d)?.op { prep.view.const_f64(idx)?.trunc().rem_euclid(4294967296.0) as u32 as i32 } else { constant(fa, webs, web)? };
    Some(n).filter(|&n| of_int(n) == SMALL)
}

pub(super) fn callee(op: Op) -> Option<u8> {
    match op {
        Op::Call { base, .. } => Some(base),
        Op::Call0 { callee, .. } | Op::Call1 { callee, .. } | Op::Call2 { callee, .. } | Op::Call3 { callee, .. }
        | Op::CallThis0 { callee, .. } | Op::CallThis1 { callee, .. } | Op::CallThis2 { callee, .. } => Some(callee),
        _ => None,
    }
}

/// The kind of everything that the function returns.
pub(super) fn returned(fa: &FuncAnalysis, webs: &Webs, kinds: &[u8]) -> u8 {
    fa.insts.iter().enumerate().fold(0, |all, (i, inst)| all | match inst.op {
        Op::Ret(r) => webs.input[i].get(&r).map_or(ANY, |&web| kinds[web]),
        Op::RetUndef => UNDEFINED,
        _ => 0,
    })
}

/// `masks` tells a constant that leaves 28 bits of a number at most.
pub(super) fn result(op: Op, of: &dyn Fn(u8) -> u8, masks: &dyn Fn(u8) -> bool) -> u8 {
    // BigInts only combine with BigInts, and an object can turn into one. Without a kind yet an operand adds nothing.
    let big = |a: u8, b: u8| if a == 0 || b == 0 { 0 } else if a & (OTHER | OBJECT) != 0 && b & (OTHER | OBJECT) != 0 { NUMBER | OTHER } else { NUMBER };
    match op {
        Op::Mov { src, .. } => of(src),
        Op::LoadUndef(_) => UNDEFINED,
        Op::LoadNull(_) => NULL,
        Op::LoadTrue(_) | Op::LoadFalse(_) | Op::Not { .. } | Op::Eq { .. } | Op::Neq { .. } | Op::StrictEq { .. } | Op::StrictNeq { .. } | Op::Lt { .. } | Op::Le { .. }
        | Op::Gt { .. } | Op::Ge { .. } | Op::InstanceOf { .. } | Op::In { .. } | Op::DeleteById { .. } | Op::DeleteByVal { .. } => BOOL,
        Op::LoadZero(_) | Op::LoadI8 { .. } | Op::BitAndU16N { .. } => SMALL,
        Op::LoadI32 { imm, .. } => of_int(imm),
        Op::LoadConstF64 { .. } => NUMBER,
        Op::LoadStr { .. } | Op::TypeOf { .. } => STRING,
        Op::NewObject { .. } | Op::NewObjectWithBuffer { .. } | Op::NewObjectWithProto { .. } | Op::NewArray { .. } | Op::NewArrayWithBuffer { .. }
        | Op::NewClosure { .. } | Op::NewClosure1 { .. } | Op::NewRestArray { .. } | Op::Construct { .. } => OBJECT,
        Op::Add { a, b, .. } | Op::AddN { a, b, .. } => {
            let (a, b) = (of(a), of(b));
            if a == 0 || b == 0 { 0 } else if a == STRING || b == STRING { STRING } else if (a | b) & (STRING | OBJECT) == 0 { big(a, b) } else { STRING | big(a, b) }
        }
        Op::BitAnd { a, b, .. } if masks(a) || masks(b) => SMALL,
        Op::BitAnd { a, b, .. } | Op::BitOr { a, b, .. } | Op::BitXor { a, b, .. } if of(a) == SMALL && of(b) == SMALL => SMALL,
        Op::Shr { a: src, .. } | Op::BitNot { src, .. } if of(src) == SMALL => SMALL,
        Op::BitAndI8N { imm, .. } if imm >= 0 => SMALL,
        Op::ShrI8 { imm, .. } if imm & 31 > 2 => SMALL,
        Op::UShrI8 { imm, .. } if imm & 31 > 3 => SMALL,
        Op::Sub { a, b, .. } | Op::SubN { a, b, .. } | Op::Mul { a, b, .. } | Op::MulN { a, b, .. } | Op::Div { a, b, .. } | Op::DivN { a, b, .. } | Op::Mod { a, b, .. }
        | Op::BitAnd { a, b, .. } | Op::BitOr { a, b, .. } | Op::BitXor { a, b, .. } | Op::Shl { a, b, .. } | Op::Shr { a, b, .. } => big(of(a), of(b)),
        Op::Neg { src, .. } | Op::BitNot { src, .. } | Op::IncDec { old: src, .. } => big(of(src), of(src)),
        Op::IncAndJLessN { ra, .. } => big(of(ra), of(ra)),
        // One operand is a number.
        Op::UShr { .. } | Op::AddI8N { .. } | Op::BitAndI8N { .. } | Op::ShlI8 { .. } | Op::ShrI8 { .. } | Op::UShrI8 { .. } => NUMBER,
        _ => ANY,
    }
}
