//! @ref LLP 0037.000#178 — prove the conversion on canonical UTF-8.
//! The runtime validates the entire span before relying on this proof.
//! No guest operation other than the existing checked push may escape.
use super::*;

// Each result bit is an OR of input bits. Bits 0..20 name the scalar,
// 21..40 name the scalar minus 65536. ONE represents a known one.
const ONE: u64 = 1 << 63;
#[derive(Clone, Copy, Eq, PartialEq)]
struct Bits([u64; 32]);

impl Bits {
    fn number(n: u32) -> Self {
        Self(std::array::from_fn(
            |i| if n & (1 << i) == 0 { 0 } else { ONE },
        ))
    }

    fn input(start: usize, bits: usize) -> Self {
        Self(std::array::from_fn(|i| {
            if i < bits { 1 << (i + start) } else { 0 }
        }))
    }

    fn or(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| {
            let b = self.0[i] | other.0[i];
            if b & ONE != 0 { ONE } else { b }
        }))
    }

    fn mask(self, n: u32) -> Self {
        Self(std::array::from_fn(|i| {
            if n & (1 << i) == 0 { 0 } else { self.0[i] }
        }))
    }

    fn shift(self, delta: i32) -> Self {
        Self(std::array::from_fn(|i| {
            self.0
                .get((i as i32 - delta) as usize)
                .copied()
                .unwrap_or(0)
        }))
    }

    fn constant(self) -> Option<Self> {
        self.0.iter().all(|&b| matches!(b, 0 | ONE)).then_some(self)
    }
}

pub(super) struct Loop<'a> {
    pub code: &'a [Inst],
    pub live: &'a [u8],
    pub src: u8,
    pub pos: u8,
    pub lead: u8,
    pub array: u8,
    pub push: u16,
    pub high: usize,
    pub tail: usize,
}

impl Loop<'_> {
    pub fn verified(&self) -> bool {
        (2..=4).all(|width| self.path(width).is_some())
    }

    fn path(&self, width: usize) -> Option<()> {
        use Op::*;
        let (prefix, size) = match width {
            2 => (0xc0, 11),
            3 => (0xe0, 16),
            4 => (0xf0, 21),
            _ => return None,
        };
        let scalar = Bits::input(0, size);
        let pair = Bits::input(21, 20);
        let mut units = if width == 4 {
            vec![
                pair.shift(-10).or(Bits::number(0xd800)),
                pair.mask(1023).or(Bits::number(0xdc00)),
            ]
        } else {
            vec![scalar]
        }
        .into_iter();
        let octet = |index: usize| {
            let shift = 6 * (width - index - 1);
            let data = scalar.shift(-(shift as i32)).mask(63);
            data.or(Bits::number(if index == 0 { prefix } else { 0x80 }))
        };
        let mut regs = vec![None; 256];
        regs[self.lead as usize] = Some(octet(0));
        let mut methods = RegSet::EMPTY;
        let mut consumed = 1;
        let mut pc = self.high;
        // Reject backward edges, unsupported effects and unknown operands.
        // No proof may write a loop-carried value except the checked index.
        for _ in 0..96 {
            if pc == self.tail {
                return (consumed == width && units.next().is_none()).then_some(());
            }
            let i = self.code.binary_search_by_key(&pc, |d| d.pc).ok()?;
            let d = self.code.get(i)?;
            let get = |r: u8| regs[usize::from(r)];
            pc += d.len;
            let mut push = false;
            let (dst, value) = match d.op {
                LoadI32 { dst, imm } => (dst, Some(Bits::number(imm as u32))),
                LoadI8 { dst, imm } => (dst, Some(Bits::number(imm as u32))),
                BitAndU16N { dst, src, imm } => (dst, Some(get(src)?.mask(imm.into()))),
                BitAndI8N { dst, src, imm } => (dst, Some(get(src)?.mask(imm as u32))),
                BitOr { dst, a, b } => (dst, Some(get(a)?.or(get(b)?))),
                ShlI8 { dst, src, imm } => (dst, Some(get(src)?.shift((imm & 31).into()))),
                UShrI8 { dst, src, imm } => (dst, Some(get(src)?.shift(-i32::from(imm & 31)))),
                SubN { dst, a, b }
                    if width == 4 && get(a)? == scalar && get(b)? == Bits::number(65536) =>
                {
                    (dst, Some(pair))
                }
                JStrictNeq { a, b, target } if target > d.pc => {
                    if get(a)?.constant()? != get(b)?.constant()? {
                        pc = target;
                    }
                    continue;
                }
                JLessN { a, b, target }
                    if target > d.pc
                        && width == 4
                        && get(a)? == Bits::number(65535)
                        && get(b)? == scalar =>
                {
                    pc = target;
                    continue;
                }
                Jmp { target } if target > d.pc => {
                    pc = target;
                    continue;
                }
                IncDec {
                    dst: key,
                    old,
                    delta: 0,
                } if old == self.pos && !self.live.contains(&key) && consumed < width => {
                    let [step, read, ..] = self.code.get(i + 1..)? else {
                        return None;
                    };
                    let GetByVal {
                        dst,
                        obj,
                        key: index,
                    } = read.op
                    else {
                        return None;
                    };
                    if index != key
                        || obj != self.src
                        || step.op
                            != (IncDec {
                                dst: old,
                                old: key,
                                delta: 1,
                            })
                    {
                        return None;
                    }
                    regs[key as usize] = None;
                    methods.remove(key);
                    pc = read.pc + read.len;
                    consumed += 1;
                    (dst, Some(octet(consumed - 1)))
                }
                GetById { dst, obj, atom, .. } if obj == self.array && atom == self.push => {
                    push = true;
                    (dst, None)
                }
                CallThis1 {
                    dst,
                    callee,
                    this_r,
                    a0,
                } if this_r == self.array
                    && methods.contains(callee)
                    && get(a0)? == units.next()? =>
                {
                    (dst, None)
                }
                CallProp1 {
                    dst, obj, a0, atom, ..
                } if obj == self.array && atom == self.push && get(a0)? == units.next()? => {
                    (dst, None)
                }
                _ => return None,
            };
            if self.live.contains(&dst) {
                return None;
            }
            if push {
                methods.insert(dst)
            } else {
                methods.remove(dst)
            }
            regs[dst as usize] = value;
        }
        None
    }
}
