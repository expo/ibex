//! @ref LLP 0037.000.001#compile-connected-regions — aggregate completed calls by live position.
//! Feedback proposes contracts only for the predicted branch. Arity, receiver,
//! closure identity and module still have to be established on every execution.
use crate::input::Input;
use ibex_aot::program::{CallSite, Program};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const MAX_BYTES: u64 = 32 << 20;
pub const RESULT: u32 = 256;
type Votes = [u32; 9];

fn bucket(token: &str) -> Result<usize, String> {
    match token {
        "?" => Ok(0),
        "number" => Ok(1),
        "string" => Ok(2),
        "bool" => Ok(3),
        "object" => Ok(4),
        "undefined" => Ok(5),
        "null" => Ok(6),
        _ => Err(format!("unknown observation {token:.32}")),
    }
}

pub fn read(
    p: &Program,
    input: &Input,
    ibc: &[u8],
    data: &str,
    mut count_site: impl FnMut(usize, u32),
) -> Result<Vec<Votes>, String> {
    let mut lines = data.lines();
    let expected = format!("IXC1 {:x}", Sha256::digest(ibc));
    if lines.next() != Some(&expected) {
        return Err("call observations do not match bytecode".into());
    }
    let mut bases = Vec::new();
    let mut at = 1;
    for body in &p.bodies {
        let end = at + body.insts.len();
        // A loop can also feed an entry parameter. Leave it unconstrained.
        let branch = input.ops[at..end].iter().any(|op| op.next.contains(&at));
        let handler = body.handlers.iter().any(|h| h.handler_pc == 0);
        bases.push((at, branch || handler));
        at = end;
    }
    let mut votes = BTreeMap::new();
    for (line_no, line) in lines.enumerate() {
        let bad = || format!("invalid call observation at line {}", line_no + 2);
        let mut w = line.split_ascii_whitespace();
        let mut number = || w.next()?.parse::<u32>().ok();
        let owner = number().ok_or_else(bad)? as usize;
        let pc = number().ok_or_else(bad)? as usize;
        let target = number().ok_or_else(bad)? as usize;
        let count = number().filter(|&n| n > 0).ok_or_else(bad)?;
        let caller = p.bodies.get(owner).ok_or_else(bad)?;
        let callee = p.bodies.get(target).ok_or_else(bad)?;
        let &index = caller.pc_to_idx.get(&pc).ok_or_else(bad)?;
        let site = CallSite::at(&caller.insts[index]).ok_or_else(bad)?;
        let result = bucket(w.next().ok_or_else(bad)?)?;
        let actuals = w.take(257).map(bucket).collect::<Result<Vec<_>, _>>()?;
        if actuals.len() != site.args.len() {
            return Err(bad());
        }
        if input.ops[bases[owner].0 + index].callee != target + 1 {
            continue;
        }
        count_site(bases[owner].0 + index, count);
        let mut add = |r: u32, kind: usize| -> Result<(), String> {
            let row = votes.entry((target, r)).or_insert_with(|| {
                let mut v = [0u32; 9];
                v[0] = target as u32 + 1;
                v[1] = r;
                v
            });
            row[2] = row[2].checked_add(count).ok_or_else(bad)?;
            if kind != 0 {
                row[2 + kind] += count;
            }
            Ok(())
        };
        add(RESULT, result)?;
        if !bases[target].1 {
            for r in callee.live_in[0]
                .iter()
                .filter(|&r| u16::from(r) < callee.meta.num_params)
            {
                add(r.into(), actuals.get(r as usize).copied().unwrap_or(5))?;
            }
        }
        if votes.len() > 1 << 20 {
            return Err("too many call positions".into());
        }
    }
    Ok(votes.into_values().collect())
}

// @ref LLP 0037.000.001#17-check-values-once-at-the-producer — feedback names a completed definition.
// One aggregate per register, in any order. Reject conflicting or repeated
// observations instead of letting the last row silently replace a mask.
pub fn definitions(input: &Input, ibc: &[u8], data: &str) -> Result<Vec<[u32; 4]>, String> {
    let mut lines = data.lines();
    let expected = format!("IXV1 {:x}", Sha256::digest(ibc));
    if lines.next() != Some(&expected) {
        return Err("value observations do not match bytecode".into());
    }
    let mut rows = Vec::new();
    for (line_no, line) in lines.enumerate() {
        let bad = || format!("invalid value observation at line {}", line_no + 2);
        let mut words = line.split_ascii_whitespace();
        let mut number = || words.next()?.parse::<u32>().ok();
        let owner = number().and_then(|x| x.checked_add(1)).ok_or_else(bad)? as usize;
        let pc = number().ok_or_else(bad)? as usize;
        let reg = number()
            .and_then(|x| u8::try_from(x).ok())
            .ok_or_else(bad)?;
        let total = number().ok_or_else(bad)?;
        let forms = number()
            .filter(|&m| (1..=crate::schema::ANY).contains(&m))
            .ok_or_else(bad)?;
        let i = input.ops[1..]
            .binary_search_by_key(&(owner, pc), |op| (op.owner, op.pc))
            .map_err(|_| bad())?
            + 1;
        if words.next().is_some()
            || total < forms.count_ones()
            || !input.ops[i].defs.iter().any(|r| r == reg)
            || rows.len() >= 1 << 20
        {
            return Err(bad());
        }
        rows.push([i as u32, reg.into(), total, forms]);
    }
    rows.sort_unstable();
    if rows.windows(2).any(|pair| pair[0][..2] == pair[1][..2]) {
        return Err("duplicate value observation".into());
    }
    Ok(rows)
}
