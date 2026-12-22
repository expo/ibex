//! @ref LLP 0004#indexed-buffer-walks — prove the next subscript and
//! independently a running sum of returned indices.
use super::*;

pub(super) struct Exact {
    pub entry: String,
    pub steps: BTreeMap<usize, String>,
    pub child_index: u8,
    pub slot: u8,
    pub floats: RegSet,
    pub carry: Option<u8>,
    pub sum: Option<u8>,
}

// The child starts with a checked word on every turn. A fast return
// precedes the store tail. Do not assume its result is the index if the
// register could have been reused on the way to that return.
fn returns_index(child: &FuncAnalysis, walk: &Walk, index: u8) -> bool {
    child
        .insts
        .iter()
        .all(|inst| !matches!(inst.op, Ret(r) if r != index))
        && child.insts[..walk.stores[0].0]
            .iter()
            .all(|inst| !op_use_def(inst.op, child.meta.num_regs).1.contains(index))
}

fn entry_integer(code: &mut String, r: u8, name: &str, range: (&str, &str), tag: usize) {
    let (lo, hi) = range;
    let _ = writeln!(
        code,
        "        double seed{r} = u64_to_f64(r{r});
        if (!(seed{r} >= {lo} && seed{r} <= {hi})) goto walk_generic_{tag};
        int64_t {name} = (int64_t)seed{r};
        if (f64_to_u64((double){name}) != r{r}) goto walk_generic_{tag};"
    );
}

impl Exact {
    pub(super) fn plan(
        fa: &FuncAnalysis,
        site: usize,
        back: usize,
        args: &[u8],
        child: &FuncAnalysis,
        walk: &Walk,
    ) -> Option<Self> {
        let IncAndJLessN { target, ra, rb } = fa.insts[back].op else {
            return None;
        };
        let top = *fa.pc_to_idx.get(&target)?;
        let (Call2 { dst, .. } | Call3 { dst, .. }) = fa.insts[site].op else {
            return None;
        };
        let mut indices = walk.index_regs.iter();
        let child_index = indices.next()?;
        let slot = *args.get(child_index as usize)?;
        if indices.next().is_some() || top == site || slot == dst {
            return None;
        }

        let defs = |i: usize| op_use_def(fa.insts[i].op, fa.meta.num_regs).1;
        let stable = |r| (top..back).all(|i| !defs(i).contains(r));
        if !stable(ra) || !stable(rb) || (site + 1..back).any(|i| defs(i).contains(slot)) {
            return None;
        }
        // Only the latch changes the counter. On success the incremented
        // counter is still below the checked immutable limit.
        let tag = fa.insts.len() + site;
        let mut entry = String::from("        /* exact caller induction */\n");
        let mut steps = BTreeMap::new();
        let mut facts = Integers::new();
        let mut locals = RegSet::EMPTY;
        let nonnegative = Bounds {
            lo: 0,
            hi: i32::MAX as i128,
        };
        for r in [ra, rb] {
            entry_integer(&mut entry, r, &format!("wi{r}"), ("0", "INT32_MAX"), tag);
            facts.insert(r, nonnegative);
        }
        steps.insert(
            back,
            format!("q{ra} = (double)++wi{ra}; if (!(wi{ra} < wi{rb})) goto walk_done_{site}"),
        );
        // Require a closed exact prefix. A failed proof retains the whole
        // ordinary double continuation, including JavaScript ToInt32.
        for i in top..site {
            let op = fa.insts[i].op;
            let (uses, _) = op_use_def(op, fa.meta.num_regs);
            for r in uses.iter() {
                if facts.contains_key(&r) {
                    continue;
                }
                if !stable(r) {
                    return None;
                }
                entry_integer(&mut entry, r, &format!("wi{r}"), ("0", "INT32_MAX"), tag);
                facts.insert(r, nonnegative);
            }
            let (d, bounds, text) = match op {
                BitAndU16N { dst, src, imm } => (dst, nonnegative, format!("wi{src} & {imm}u")),
                BitAndI8N { dst, src, imm } if imm >= 0 => {
                    (dst, nonnegative, format!("wi{src} & {imm}"))
                }
                BitAnd { dst, a, b }
                    if [a, b].into_iter().any(|r| {
                        facts
                            .get(&r)
                            .is_some_and(|x| x.lo >= 0 && x.hi <= i32::MAX as i128)
                    }) =>
                {
                    (dst, nonnegative, format!("wi{a} & wi{b}"))
                }
                _ => integer_expr(op, &facts)?,
            };
            if !locals.contains(d) {
                let _ = writeln!(entry, "        int64_t wi{d};");
                locals.insert(d);
            }
            facts.insert(d, bounds);
            steps.insert(i, format!("wi{d} = {text}; q{d} = (double)wi{d}"));
        }
        let last = facts.get(&slot)?;
        if !locals.contains(slot) || last.lo < 0 || last.hi > i32::MAX as i128 {
            return None;
        }
        entry_integer(&mut entry, slot, "next_slot", ("0", "INT32_MAX"), tag);
        steps
            .get_mut(&(site - 1))?
            .push_str(&format!("; next_slot = wi{slot}"));

        // Only this one definition changes the sum. Even 256 unsigned
        // words added to either seed bound stay strictly inside ±2^53.
        let mut sum = None;
        if let Add { dst: s, a, b } | AddN { dst: s, a, b } = fa.insts[site + 1].op
            && ((a == s && b == dst) || (b == s && a == dst))
            && s != ra
            && s != dst
            && (top..back).all(|i| i == site + 1 || !defs(i).contains(s))
            && returns_index(child, walk, child_index)
        {
            entry.push_str("        /* exact caller sum */\n");
            entry_integer(&mut entry, s, "total", ("-0x1p52", "0x1p52"), tag);
            steps.insert(
                site + 1,
                format!("total += (int64_t)q{dst}; q{s} = (double)total"),
            );
            sum = Some(s);
        }
        // A private float accumulator can stay in a double register as
        // long as no argument observes it. Only the last addition writes it.
        let mut carry = None;
        if sum.is_none()
            && back > site + 1
            && let Add { dst: s, a, b } | AddN { dst: s, a, b } = fa.insts[back - 1].op
            && (s == a || s == b)
            && s != ra
            && s != dst
            && !args.contains(&s)
            && (top..back - 1).all(|i| !defs(i).contains(s))
        {
            let _ = writeln!(entry, "        double carried_sum = u64_to_f64(r{s});");
            carry = Some(s);
        }
        // Two co-indexed views often have the same length. Expose that
        // equality once so the C optimizer can merge dominated checks.
        let floats = walk.loop_arrays.difference(walk.index_arrays(child));
        if let GetByVal { obj, key, .. } = child.insts[0].op
            && key == child_index
            && walk.index_arrays(child).contains(obj)
            && floats.len() == 1
        {
            let other = floats.iter().next()?;
            let _ = writeln!(
                entry,
                "        if (len{other} != len{obj}) goto walk_generic_{tag};"
            );
        }
        Some(Self {
            carry,
            entry,
            steps,
            child_index,
            slot,
            floats,
            sum,
        })
    }
}
