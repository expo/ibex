//! Emit functions into copies of a `ModuleBuilder` and merge them back in order.
//!
//! Merging assigns every string, constant and template the id that emitting the same
//! functions one after another would have assigned, so the module is byte-identical.
//!
//! @ref LLP 0019.003#6-source-loader — compile a large source graph on every core

use crate::decode::decode_inst;
use crate::format::{FuncBuild, LiteralConst, ModuleBuilder, rd_u16, rd_u32};
use crate::spec::OperandKind;

const NARROW: usize = 1 << 16;

/// The pool sizes of a fork after it emitted one function.
#[derive(Clone, Copy, Default)]
pub struct ForkMark {
    strings: usize,
    consts: usize,
    objects: usize,
    arrays: usize,
}

/// The final id of everything a fork added, filled in as its functions merge.
pub struct ForkMerge {
    fork: ModuleBuilder,
    at: ForkMark,
    strings: Vec<u32>,
    consts: Vec<u16>,
    objects: Vec<u16>,
    arrays: Vec<u16>,
}

/// What a merged function added to the shared pools that have a size limit.
pub struct ForkAdded {
    pub consts: Vec<f64>,
    pub objects: usize,
    pub arrays: usize,
}

impl ModuleBuilder {
    /// A builder with the same strings and constants, and no functions or templates.
    pub fn fork(&self) -> Self {
        let mut fork = Self::new();
        fork.strings.clone_from(&self.strings);
        fork.string_map.clone_from(&self.string_map);
        fork.consts.clone_from(&self.consts);
        fork
    }

    pub fn fork_mark(&self) -> ForkMark {
        ForkMark {
            strings: self.strings.len(),
            consts: self.consts.len(),
            objects: self.obj_tmpls.len(),
            arrays: self.arr_tmpls.len(),
        }
    }
}

impl ForkMerge {
    /// `base` is the builder's mark when it was forked.
    pub fn new(fork: ModuleBuilder, base: ForkMark) -> Self {
        Self {
            fork,
            at: ForkMark { objects: 0, arrays: 0, ..base },
            strings: (0..base.strings as u32).collect(),
            consts: (0..base.consts).map(|id| id as u16).collect(),
            objects: Vec::new(),
            arrays: Vec::new(),
        }
    }

    /// What the function ending at `end` added, so the caller can apply its limits first.
    pub fn added(&self, end: ForkMark) -> ForkAdded {
        ForkAdded {
            consts: self.fork.consts[self.at.consts..end.consts].to_vec(),
            objects: end.objects - self.at.objects,
            arrays: end.arrays - self.at.arrays,
        }
    }

    /// Move the pools of the function ending at `end` into `module` and renumber its code.
    /// Returns false when an id crossed the 16-bit limit that instruction selection
    /// depends on. The caller must then emit that function again into `module`, which
    /// keeps none of its templates.
    pub fn merge(&mut self, module: &mut ModuleBuilder, function: &mut FuncBuild, end: ForkMark) -> bool {
        let templates = (module.obj_tmpls.len(), module.arr_tmpls.len());
        let mut same = end.strings <= NARROW;
        for string in &self.fork.strings[self.at.strings..end.strings] {
            self.strings.push(module.intern_pooled(string));
        }
        for &number in &self.fork.consts[self.at.consts..end.consts] {
            self.consts.push(module.add_const_f64(number));
        }
        let strings = &self.strings;
        let literal = |value| match value {
            LiteralConst::Str(id) => LiteralConst::Str(strings[id as usize]),
            other => other,
        };
        for entries in &mut self.fork.obj_tmpls[self.at.objects..end.objects] {
            let entries: Vec<_> = std::mem::take(entries)
                .into_iter()
                .map(|(key, value)| (strings[key as usize], literal(value)))
                .collect();
            same &= entries.iter().all(|&(key, _)| (key as usize) < NARROW);
            self.objects.push(module.add_obj_template(entries));
        }
        for entries in &mut self.fork.arr_tmpls[self.at.arrays..end.arrays] {
            let entries = std::mem::take(entries).into_iter().map(literal).collect();
            self.arrays.push(module.add_arr_template(entries));
        }
        self.at = end;
        function.name_str = strings[function.name_str as usize];
        let merged = same && self.renumber(&mut function.code);
        if !merged {
            module.obj_tmpls.truncate(templates.0);
            module.arr_tmpls.truncate(templates.1);
        }
        merged
    }

    fn renumber(&self, code: &mut [u8]) -> bool {
        let mut pc = 0;
        while pc < code.len() {
            let Ok(inst) = decode_inst(code, pc) else {
                return false;
            };
            let (len, spec) = (inst.len, inst.opcode.spec());
            let ins = &mut code[pc..pc + len];
            for operand in spec.operands {
                let at = operand.byte_offset as usize;
                let id = match operand.kind {
                    OperandKind::StrU32 => {
                        let id = self.strings[rd_u32(ins, at) as usize];
                        ins[at..at + 4].copy_from_slice(&id.to_le_bytes());
                        continue;
                    }
                    OperandKind::StrU16 | OperandKind::AtomU16 => {
                        match u16::try_from(self.strings[rd_u16(ins, at) as usize]) {
                            Ok(id) => id,
                            Err(_) => return false,
                        }
                    }
                    OperandKind::ConstU16 => self.consts[rd_u16(ins, at) as usize],
                    OperandKind::ObjTmplU16 => self.objects[rd_u16(ins, at) as usize],
                    OperandKind::ArrTmplU16 => self.arrays[rd_u16(ins, at) as usize],
                    // Only `optimize_layout` emits these, after every merge.
                    OperandKind::StrU8
                    | OperandKind::AtomU8
                    | OperandKind::ObjTmplU8
                    | OperandKind::ArrTmplU8 => return false,
                    _ => continue,
                };
                ins[at..at + 2].copy_from_slice(&id.to_le_bytes());
            }
            pc += len;
        }
        true
    }
}
