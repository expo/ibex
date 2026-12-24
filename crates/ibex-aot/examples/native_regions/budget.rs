//! @ref LLP 0037.000.001#18-choose-producer-checks-together — price two checked proposals.
//! The result is a subset of the observations. The user must run the ordinary
//! solver and verifier again. No flow certificate supplies a type proof.
mod demand;
mod flow;

use crate::schema::{ANY, BINDING, HEADER};
use crate::validate::{self, PLAN};
use crate::{Input, Program};
use flow::Network;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::io::{Read, Write};

struct Tables<'a> {
    plans: &'a [[u32; PLAN]],
    nodes: &'a [[u32; 10]],
    slots: &'a [[u32; BINDING]],
    links: &'a [[u32; 4]],
}

impl<'a> Tables<'a> {
    fn new(input: &Input, words: &'a [u32]) -> Self {
        let n = input.ops.len();
        let (plans, rest) = words[input.functions..].split_at(n * PLAN);
        let (nodes, rest) = rest.split_at(n * 10);
        let (slots, links) = rest.split_at(input.graph.slots * BINDING);
        Self {
            plans: plans.as_chunks().0,
            nodes: nodes.as_chunks().0,
            slots: slots.as_chunks().0,
            links: links.as_chunks().0,
        }
    }

    // Count before installing the result, including the old destination
    // if an exception handler needs it. Copies use their source name.
    fn visit(
        &self,
        mut observe: impl FnMut(usize, &[usize; 256]) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut names = [0usize; 256];
        for (i, node) in self.nodes.iter().enumerate().skip(1) {
            let [first, defs, limit, leader, ..] = *node;
            if leader != 0 {
                names.fill(0);
                for slot in &self.slots[first as usize..defs as usize] {
                    names[slot[0] as usize] = slot[1] as usize;
                }
            }
            observe(i, &names)?;
            for slot in &self.slots[defs as usize..limit as usize] {
                names[slot[0] as usize] = slot[1] as usize;
            }
        }
        Ok(())
    }

    fn pending(
        &self,
        sites: &[u64],
        mut save: impl FnMut(usize, u64) -> Result<(), String>,
    ) -> Result<(), String> {
        self.visit(|i, names| {
            let plan = &self.plans[i];
            if sites[i] != 0 && matches!(plan[16] & 255, 1 | 3) {
                for (word, &mask) in plan[8..16].iter().enumerate() {
                    let mut bits = mask;
                    while bits != 0 {
                        let name = names[32 * word + bits.trailing_zeros() as usize];
                        if name == 0 {
                            return Err("missing pending SSA name".into());
                        }
                        save(name, sites[i])?;
                        bits &= bits - 1;
                    }
                }
            }
            Ok(())
        })
    }
}

struct Bid {
    network: Network,
    offers: Vec<(usize, usize)>,
}

impl Bid {
    fn build(input: &Input, sites: &[u64], before: &[u32], after: &[u32]) -> Result<Self, String> {
        let base = Tables::new(input, before);
        let full = Tables::new(input, after);
        if full.nodes != base.nodes || full.plans != base.plans || sites.len() != full.nodes.len() {
            return Err("incompatible price inputs".into());
        }
        // One vertex per changed name. A guarded result whose class
        // stays fixed may also have a vertex for avoiding its return check.
        let mut vertex = vec![0; full.slots.len()];
        let mut net = Network {
            vertices: 2,
            edges: Vec::new(),
        };
        for (i, (old, new)) in base.slots.iter().zip(full.slots).enumerate() {
            if old[..2] != new[..2] || (old[2] != new[2] && old[2] != ANY) {
                return Err("incompatible producer names".into());
            }
            if old[2] != new[2] || (i >= 2 && i <= input.functions && new[3] != 0) {
                vertex[i] = net.vertices as u32;
                net.vertices += 1;
            }
        }
        if net.vertices > 1 << 20 {
            return Err("guard budget has too many names".into());
        }
        let mut offers = Vec::new();
        for (obs, &[i, reg, cost, _]) in input.graph.locals.iter().enumerate() {
            let [_, first, end, ..] = full.nodes[i as usize];
            for (j, &v) in vertex
                .iter()
                .enumerate()
                .take(end as usize)
                .skip(first as usize)
            {
                if full.slots[j][0] == reg && full.slots[j][3] != base.slots[j][3] {
                    if v == 0 {
                        return Err("missing producer vertex".into());
                    }
                    offers.push((obs, v as usize));
                    net.edges.push((v, 1, u64::from(cost)));
                }
            }
        }
        let mut reward = vec![0u64; net.vertices];
        let mut credit = |id: usize, n: u64| -> Result<(), String> {
            let v = vertex[id] as usize;
            if v == 0 {
                return Err("unpriced dependency".into());
            }
            reward[v] = reward[v].checked_add(n).ok_or("guard credit overflow")?;
            Ok(())
        };
        full.pending(sites, |id, count| {
            if full.slots[id][2] == base.slots[id][2] {
                return Ok(());
            }
            let words = match full.slots[id][4] {
                0 | 1 => 0,
                2 | 3 => 2,
                _ => 1,
            };
            credit(
                id,
                count.checked_mul(words).ok_or("pending credit overflow")?,
            )
        })?;
        // A post-call check can disappear only if all contributing
        // normal returns satisfy the result contract. For inputs the
        // checked name at that particular call is sufficient.
        for (old, new) in base.links.iter().zip(full.links) {
            if old[..2] != new[..2] {
                return Err("incompatible price edges".into());
            }
            if old[2] != 0 && new[2] == 0 {
                credit(new[0] as usize, sites[(old[2] >> 1) as usize])?;
            }
        }
        let start = net.edges.len();
        if input.demand {
            demand::add(input, sites, &base, &full, &vertex, &mut net, &mut reward)?;
        }
        let end = net.edges.len();
        let mut hard = 1u64;
        for (v, &gain) in reward.iter().enumerate() {
            if gain > 0 {
                hard = hard.checked_add(gain).ok_or("guard budget overflow")?;
                net.edges.push((0, v as u32, gain));
            }
        }
        // Rejecting all rewards costs less than cutting a single
        // prerequisite, including those for complete operand groups.
        for (_, _, capacity) in &mut net.edges[start..end] {
            *capacity = hard;
        }
        for &[src, dst, _, _] in full.links {
            let (i, j) = (src as usize, dst as usize);
            if base.slots[i][2] != full.slots[i][2] && vertex[j] != 0 && i != j {
                net.edges.push((vertex[j], vertex[i], hard));
                if net.edges.len() > 1 << 22 {
                    return Err("too many prerequisite edges".into());
                }
            }
        }
        Ok(Self {
            network: net,
            offers,
        })
    }

    fn observations(
        &self,
        selected: &[bool],
        input: &Input,
        ibc: &[u8],
    ) -> Result<Vec<u8>, String> {
        let mut out = format!("IXV1 {:x}\n", Sha256::digest(ibc)).into_bytes();
        for &(row, v) in &self.offers {
            if selected[v] {
                let [i, r, n, mask] = input.graph.locals[row];
                let op = &input.ops[i as usize];
                writeln!(out, "{} {} {r} {n} {mask}", op.owner - 1, op.pc)
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(out)
    }
}

pub fn run(
    p: &Program,
    mut input: Input,
    ibc: &[u8],
    sites: &[u64],
    args: &[OsString],
) -> Result<(), String> {
    let mut identity = Sha256::new();
    let mut read = |input: &Input, file: &OsString| -> Result<Vec<u32>, String> {
        let request = input.encode(ibc);
        identity.update(&request[..HEADER]);
        let mut data = Vec::new();
        std::fs::File::open(file)
            .and_then(|f| {
                f.take(validate::output_size(input) as u64 + 1)
                    .read_to_end(&mut data)
            })
            .map_err(|e| e.to_string())?;
        validate::checked(p, input, &request, &data).map(|(_, words)| words)
    };
    let locals = std::mem::take(&mut input.graph.locals);
    let before = read(&input, &args[5])?;
    input.graph.locals = locals;
    let after = read(&input, &args[6])?;
    let bid = Bid::build(&input, sites, &before, &after)?;
    let request = bid.network.encode(&identity.finalize())?;
    let bytes = if args[0] == "price" {
        request
    } else {
        let mut data = Vec::new();
        std::io::stdin()
            .lock()
            .take(bid.network.output_size() as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        let selected = bid.network.verify(&request, &data)?;
        bid.observations(&selected, &input, ibc)?
    };
    std::io::stdout()
        .lock()
        .write_all(&bytes)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
