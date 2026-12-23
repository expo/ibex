//! @ref LLP 0037.000#137 — number per-invocation field locations.
//! The static keys predict sharing. Only identical live slots can share
//! a value, and a write must have its own successful store binding.
use super::*;
use layout::Layout;

pub(super) struct Field {
    pub role: usize,
    pub atom: u16,
    pub write: bool,
    pub hot: bool,
    pub integer: bool,
}

impl Layout {
    pub fn group(&self, i: usize) -> usize {
        let key = &self.fields[i];
        self.fields[..i]
            .iter()
            .position(|f| f.role == key.role && f.atom == key.atom)
            .unwrap_or(i)
    }

    // @ref LLP 0037.000.000#3 — close the entire alias group after
    // lowering every child. One general writer forces tagged shadowing
    // in every activation. A hot site guarantees that pin filled raw[k].
    fn integer_group(&self, k: usize) -> bool {
        let first = &self.fields[k];
        let mut required = false;
        for field in self
            .fields
            .iter()
            .filter(|f| f.role == first.role && f.atom == first.atom)
        {
            if !field.integer {
                return false;
            }
            required |= field.hot && !field.write;
        }
        required
    }

    pub fn integer_key(&self, k: usize) -> String {
        format!("ib4_smi_{}_{}", self.root, k)
    }

    // A getter can reuse an unboxed slot only after comparing actual
    // addresses. A unique hot integer is a candidate, never the proof.
    fn index_slot(&self, role: usize) -> Option<usize> {
        let mut ints = self
            .fields
            .iter()
            .enumerate()
            .filter(|(i, f)| f.role == role && f.hot && !f.write && self.integer_group(*i));
        let (first, _) = ints.next()?;
        let key = self.group(first);
        ints.all(|(i, _)| self.group(i) == key).then_some(first)
    }

    pub fn index_name(&self, role: usize) -> String {
        format!("ib4_index_{}_{}", self.root, role)
    }

    pub fn integer_constants(&self, out: &mut String) {
        if self.level >= Level::Index {
            for role in self
                .lengths
                .iter()
                .filter(|l| l.3)
                .map(|l| l.0)
                .collect::<BTreeSet<_>>()
            {
                let id = self.index_slot(role).map_or(0, |i| 1 + self.group(i));
                writeln!(out, "enum {{ {}={id} }};", self.index_name(role)).unwrap();
            }
        }
        for k in 0..self.fields.len() {
            if self.group(k) == k {
                writeln!(
                    out,
                    "enum {{ {}={} }};",
                    self.integer_key(k),
                    u8::from(self.integer_group(k))
                )
                .unwrap();
            }
        }
    }

    pub fn sync(&self, shadow: Option<usize>, write: bool, typed: bool, reg: u8) -> String {
        let Some(k) = shadow else {
            return String::new();
        };
        if self.level >= Level::Guarded {
            let actual = "unpack_sv(c,rd_u32(c+place.storage+place.offset))";
            return if write {
                let value = if typed {
                    format!("v{reg}")
                } else {
                    actual.to_owned()
                };
                if self.level >= Level::Integers {
                    format!(
                        "layout->raw[{k}]=rd_u32(c+place.storage+place.offset); layout->full[{k}]={value};"
                    )
                } else {
                    format!("layout->full[{k}]={value};")
                }
            } else if self.verify {
                format!("if(layout->full[{k}]!={actual}) __builtin_trap();")
            } else {
                String::new()
            };
        }
        if write {
            format!("layout->raw[{k}]=rd_u32(c+place.storage+place.offset);")
        } else if self.verify {
            format!("if(layout->raw[{k}]!=rd_u32(c+place.storage+place.offset)) __builtin_trap();")
        } else {
            String::new()
        }
    }

    pub fn pin(&self, out: &mut String, start: usize) {
        let n = self.fields.len();
        let size = n.max(1);
        let mut keys = String::new();
        for (i, field) in self.fields.iter().enumerate() {
            let value = self.group(i) + if field.write { 128 } else { 0 };
            write!(keys, "{value},").unwrap();
        }
        writeln!(
            out,
            r#"    static const uint8_t groups[{size}u+1u]={{{keys}0}};
    uint32_t raw[{size}u];
    if (!ib4_pin(c,data,groups,raw,{n}u)) {{ *resume={start}u; return DISPATCH_OK; }}"#
        )
        .unwrap();
        if self.level < Level::Guarded {
            return;
        }
        writeln!(
            out,
            "    uint64_t full[{size}]; ib4_expand(c,data,groups,full,{n}u);"
        )
        .unwrap();
        let miss = format!("{{ *resume={start}u; return DISPATCH_OK; }}");
        for (i, f) in self.fields.iter().enumerate().filter(|(_, f)| f.hot) {
            let writable = if f.write {
                format!(
                    " || (data[{}].header & (FLAG_FROZEN | FLAG_IMMUTABLE_PROTO | FLAG_NON_EXTENSIBLE))",
                    f.role
                )
            } else {
                String::new()
            };
            writeln!(out, "    if(!offsets[{i}].storage{writable}) {miss}").unwrap();
        }
        if self.level >= Level::Scalars {
            writeln!(out, "    int32_t numbers[{size}]; data->numbers=numbers;").unwrap();
            for k in 0..n {
                if self.group(k) == k && self.integer_group(k) {
                    writeln!(out,"    if((raw[{k}]&STAG_MASK)!=STAG_SMI) {miss} numbers[{k}]=(int32_t)raw[{k}]>>3;").unwrap();
                }
            }
        }
        for &(k, expected) in self.fixed.iter().collect::<BTreeSet<_>>() {
            let role = self.methods[k].role;
            let present = if self.demand {
                format!("targets[{k}].closure && ")
            } else {
                String::new()
            };
            writeln!(out, "    if({present}!ib4_fixed(c,data+{role},targets[{k}].closure,{expected}u,groups,{n}u)) {miss}").unwrap();
        }
        for &(role, frames, offset, hot) in self.lengths.iter().collect::<BTreeSet<_>>() {
            if hot {
                if self.level >= Level::Index
                    && let Some(i) = self.index_slot(role)
                {
                    writeln!(
                        out,
                        "    if (!ib4_same(data[{role}].index, offsets[{i}])) {miss}"
                    )
                    .unwrap();
                }
                writeln!(out, "    if (!data[{role}].index.storage || vm->aot_depth>IBEX_AOT_MAX_DEPTH-{frames}u || vm->frames_end-base<={frames}u || vm->reg_stack_end-(win+base->num_regs)<{offset}u+data[{role}].getter_regs) {miss}").unwrap();
            }
        }
        // @ref LLP 0037.000.000#3 — binding still runs before any
        // effect. A missing target forces recovery only at its use.
        if self.demand {
            return;
        }
        for (i, _) in self.methods.iter().enumerate().filter(|(_, m)| m.hot) {
            writeln!(out, "    if(!targets[{i}].closure) {miss}").unwrap();
        }
    }
}
