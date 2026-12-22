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
        if matches!(fa.insts[index].op, GetUpval { .. }) {
            self.capture_chain(out, ctx, index);
            return;
        }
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

    // @ref LLP 0004#literal-dispatch — read each live binding in source order.
    // A miss can replay the prefix because no getter or guest code ran there.
    fn capture_chain(&mut self, out: &mut String, ctx: &EmitCtx<'_>, index: usize) {
        use DecodedOp::*;
        let fa = ctx.fa;
        if self.covered.contains(&index) || !fa.has_loops {
            return;
        }
        let Some(JStrictEq {
            a: key, b: value, ..
        }) = fa.insts.get(index + 2).map(|i| i.op)
        else {
            return;
        };
        let GetUpval { dst: tmp, .. } = fa.insts[index].op else {
            return;
        };
        if key == value
            || tmp == key
            || tmp == value
            || [key, value, tmp].iter().any(|r| ctx.lazy.contains_key(r))
        {
            return;
        }
        let mut cases = Vec::new();
        let (triples, _) = fa.insts[index..].as_chunks::<3>();
        for (j, triple) in triples.iter().take(24).enumerate() {
            let GetUpval { dst, idx } = triple[0].op else {
                break;
            };
            let JStrictEq { a, b, target } = triple[2].op else {
                break;
            };
            if dst != tmp
                || a != key
                || b != value
                || target <= triple[2].pc
                || triple[usize::from(j == 0)..]
                    .iter()
                    .any(|i| fa.label_pcs.contains(&i.pc))
            {
                break;
            }
            let cell = match triple[1].op {
                LoadCell { dst, cell }
                    if cell == tmp && dst == value && fa.upval_demands.cell.contains(idx) =>
                {
                    true
                }
                GetByIdx { dst, obj, idx: 0 } if obj == tmp && dst == value => false,
                _ => break,
            };
            cases.push((idx, cell, target));
        }
        let Some(miss) = fa.insts.get(index + cases.len() * 3) else {
            return;
        };
        // Pay for the extra copy only if a backedge spans the comparisons.
        let first = fa.insts[index].pc;
        if cases.len() < 4
            || !fa.insts[index + cases.len() * 3..]
                .iter()
                .any(|i| i.op.jump_target().is_some_and(|t| t <= first))
        {
            return;
        }
        let miss = self.target(fa, miss.pc);
        let _ = writeln!(
            out,
            "    if ((r{key} & PTAG_MASK) == PTAG_STRING) do {{ /* captured string dispatch */
        const uint8_t *captures = cage + (uint32_t)fp->closure + OFF_CL_UPVALS;
        uint32_t n = rd_u32(cage + (uint32_t)r{key} + OFF_HDR_EXTRA);
        uint32_t cap, sv;"
        );
        for (j, (idx, cell, target)) in cases.iter().enumerate() {
            self.covered.insert(index + j * 3);
            let _ = writeln!(out, "        cap = rd_u32(captures + 4u * {idx}u);");
            if *cell {
                out.push_str(
                    "        cap &= ~STAG_MASK;
        sv = rd_u32(cage + cap + OFF_UPVAL_VALUE);\n",
                );
            } else {
                out.push_str(
                    "        if ((cap & STAG_MASK) != STAG_OBJECT) break;
        { const uint8_t *o = cage + cap;
          uint32_t m = rd_u32(o);
          if ((m & (0xffu | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY ||
              (m >> 16) != 1u || !rd_u32(o + OFF_HDR_EXTRA)) break;
          uint32_t s = rd_u32(o + OFF_ARR_STORAGE);
          if (!s || !rd_u32(cage + s + OFF_SVA_LEN)) break;
          sv = rd_u32(cage + s + OFF_SVA_SLOTS); }\n",
                );
            }
            let tag = if *cell { "PTAG_CELL" } else { "PTAG_OBJECT" };
            // All string layouts store UTF-16 length in the header. Keep the
            // exact loaded string even when equality was by contents.
            let _ = writeln!(
                out,
                "        if ((sv & STAG_MASK) != STAG_STRING) break;
        sv &= ~STAG_MASK;
        if (sv == (uint32_t)r{key} || (rd_u32(cage + sv + OFF_HDR_EXTRA) == n &&
            inline_str_strict_eq(vm, cage, r{key}, PTAG_STRING | sv))) {{
            r{tmp} = {tag} | cap; r{value} = PTAG_STRING | sv; goto L_pc_{target};
        }}"
            );
            if j + 1 == cases.len() {
                let _ = writeln!(
                    out,
                    "        r{tmp} = {tag} | cap; r{value} = PTAG_STRING | sv; goto {miss};"
                );
            }
        }
        out.push_str("    } while (0);\n");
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
