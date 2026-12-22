//! @ref LLP 0004#literal-dispatch — fuse forward comparisons on a single register.
use super::*;

#[derive(Default)]
pub(super) struct Dispatch {
    covered: BTreeSet<usize>,
    fallthroughs: BTreeSet<usize>,
}

struct Case<'a> {
    index: usize,
    sid: u32,
    text: &'a [u8],
    hit: usize,
    miss: usize,
}

impl Dispatch {
    pub(super) fn label(&self, out: &mut String, pc: usize) {
        if self.fallthroughs.contains(&pc) {
            let _ = writeln!(out, "literal_next_{pc}: ;");
        }
    }

    pub(super) fn emit(&mut self, out: &mut String, ctx: &EmitCtx<'_>, index: usize) {
        use DecodedOp::*;
        let fa = ctx.fa;
        let LoadStr { dst, .. } = fa.insts[index].op else {
            return;
        };
        if self.covered.contains(&index) {
            return;
        }
        let Some(JStrictEq { a: key, .. } | JStrictNeq { a: key, .. }) =
            fa.insts.get(index + 1).map(|i| i.op)
        else {
            return;
        };
        if key == dst || ctx.lazy.contains_key(&key) {
            return;
        }
        // An independent entry at the first literal need not have read the field.
        let source = index.checked_sub(1).and_then(|prev| {
            let GetById {
                obj,
                dst: reg,
                atom,
                ..
            } = fa.insts[prev].op
            else {
                return None;
            };
            (reg == key && obj != key && obj != dst && !fa.label_pcs.contains(&fa.insts[index].pc))
                .then_some((obj, atom, ctx.cse.private_slots[prev]?))
        });
        let mut cases = Vec::new();
        let mut i = index;
        while cases.len() < 48 && i + 2 < fa.insts.len() {
            let LoadStr { dst: tmp, sid } = fa.insts[i].op else {
                break;
            };
            let cmp = &fa.insts[i + 1];
            let next = fa.insts[i + 2].pc;
            if tmp != dst || fa.label_pcs.contains(&cmp.pc) {
                break;
            }
            let (hit, miss) = match cmp.op {
                JStrictEq { a, b, target } if a == key && b == dst => (target, next),
                JStrictNeq { a, b, target } if a == key && b == dst => (next, target),
                _ => break,
            };
            if hit <= cmp.pc || miss <= cmp.pc {
                break;
            }
            let Some(s) = ctx.view.string_entry(sid) else {
                break;
            };
            if s.is_two_byte || !(1..=32).contains(&s.raw.len()) || !s.raw.is_ascii() {
                break;
            }
            cases.push(Case {
                index: i,
                sid,
                text: s.raw,
                hit,
                miss,
            });
            let Some(&next_i) = fa.pc_to_idx.get(&miss) else {
                return;
            };
            i = next_i;
            // A private slot is an effect-free load. Neither the object nor the
            // key changes on this edge, even when it jumps over a case body.
            if let GetById {
                obj,
                atom,
                dst: reg,
                ..
            } = fa.insts[i].op
                && reg == key
                && let Some(slot) = ctx.cse.private_slots[i]
                && source == Some((obj, atom, slot))
            {
                i += 1;
            }
        }
        if cases.len() < 4 {
            return;
        }
        let last = cases.last().unwrap();
        let mut groups = BTreeMap::<usize, Vec<&Case>>::new();
        let _ = write!(out, "    if ((r{key} & PTAG_MASK) == PTAG_STRING && (");
        for (j, c) in cases.iter().enumerate() {
            self.covered.insert(c.index);
            let n = c.text.len();
            let bucket = if n == 1 { 0 } else { n << 8 } | usize::from(c.text[0]);
            groups.entry(bucket).or_default().push(c);
            if j != 0 {
                out.push_str(" & ");
            }
            let _ = write!(out, "(vm->mod_strings[{}u] != 0u)", c.sid);
        }
        let max = cases.iter().map(|c| c.text.len()).max().unwrap();
        let _ = writeln!(
            out,
            ")) {{ /* literal dispatch */
        const uint8_t *_p = cage + (uint32_t)r{key};
        uint32_t _n = rd_u32(_p + OFF_HDR_EXTRA);
        if ((rd_u32(_p) & (0xffu | FLAG_TWO_BYTE)) == CELL_STRING_INLINE &&
            _n && _n <= {max}u && rd_u32(_p + OFF_STR_INLINE_BYTE_LEN) >= _n) {{
            _p += OFF_STR_INLINE_DATA;
            switch (_n == 1u ? *_p : (_n << 8) | *_p) {{"
        );
        for (bucket, group) in groups {
            let _ = writeln!(out, "            case {bucket}u:");
            for c in group {
                if c.text.len() > 1 {
                    out.push_str("                if (!memcmp(_p, \"");
                    for b in c.text {
                        let _ = write!(out, "\\x{b:02x}");
                    }
                    let _ = write!(out, "\", {}u)) ", c.text.len());
                }
                let label = self.target(fa, c.hit);
                let _ = writeln!(
                    out,
                    "{{ r{dst} = PTAG_STRING | vm->mod_strings[{}u]; goto {label}; }}",
                    c.sid
                );
                if c.text.len() == 1 {
                    break;
                }
            }
            out.push_str("                break;\n");
        }
        let miss = self.target(fa, last.miss);
        let _ = writeln!(
            out,
            "            }}
            r{dst} = PTAG_STRING | vm->mod_strings[{}u]; goto {miss};
        }}
    }}",
            last.sid
        );
    }

    fn target(&mut self, fa: &FuncAnalysis, pc: usize) -> String {
        if fa.label_pcs.contains(&pc) {
            format!("L_pc_{pc}")
        } else {
            self.fallthroughs.insert(pc);
            format!("literal_next_{pc}")
        }
    }
}
