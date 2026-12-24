//! @ref LLP 0037.000.001#19-price-operations-with-all-their-operands — one benefit for a complete set of operands.
use super::{Input, Network, Tables};
use crate::schema::COPY;

// A count at the same site takes precedence. At an unobserved instruction,
// carry the last count within this block only. The traffic model does not
// imply successful execution, dominance or a type.
fn traffic(input: &Input, sites: &[u64]) -> Vec<u64> {
    let mut visits = sites.to_vec();
    for &[i, _, count, _] in &input.graph.locals {
        let n = &mut visits[i as usize];
        *n = (*n).max(u64::from(count));
    }
    visits
}

pub(super) fn add(
    input: &Input,
    sites: &[u64],
    base: &Tables<'_>,
    full: &Tables<'_>,
    vertex: &[u32],
    net: &mut Network,
    reward: &mut Vec<u64>,
) -> Result<(), String> {
    let visits = traffic(input, sites);
    let mut estimate = 0;
    let mut needs = Vec::new();
    full.visit(|i, names| {
        if visits[i] != 0 || full.nodes[i][3] != 0 {
            estimate = visits[i];
        }
        if estimate == 0 || input.graph.sites[i][0] & COPY != 0 {
            return Ok(());
        }

        // Ignore already-encoded inputs. A single operand that still
        // needs a tagged word disqualifies the entire operation.
        needs.clear();
        for r in input.ops[i].uses.iter() {
            let id = names[r as usize];
            if id == 0 {
                return Err("missing consumer SSA name".into());
            }
            if full.slots[id][4] == 0 {
                return Ok(());
            }
            if base.slots[id][4] == 0 {
                if vertex[id] == 0 {
                    return Err("missing operand prerequisite".into());
                }
                needs.push(vertex[id]);
            }
        }
        if needs.is_empty() {
            return Ok(());
        }
        needs.sort_unstable();
        needs.dedup();
        if net.vertices >= 1 << 20 || net.edges.len() + needs.len() > 1 << 22 {
            return Err("too many operand dependencies".into());
        }
        // Bid::build sets every dependency above the total credit once
        // all vertices have been priced. A partial group earns nothing.
        let group = net.vertices as u32;
        net.vertices += 1;
        reward.push(estimate);
        net.edges.extend(needs.iter().map(|&v| (group, v, 0)));
        Ok(())
    })
}
