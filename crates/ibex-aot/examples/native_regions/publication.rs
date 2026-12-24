//! @ref LLP 0037.000.001#27-keep-an-ordinary-continuation — materialize the old
//! destination before an effect, then treat its replacement as a fresh local.
use crate::{Input, Program, capacity, input::ENTRY, schema::HEADER};
use ibex_aot::analyze::{DecodedOp, RegSet};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::{Read, Write};

const RESET: u32 = 1;
const BRIDGE: u32 = 2;
const CUT: u32 = 4;

#[derive(Clone, Copy, Default)]
struct Boundary {
    owner: usize,
    next: [usize; 2],
    flags: u32,
    live: RegSet,
    defs: RegSet,
}

fn boundaries(program: &Program, input: &Input) -> Result<Vec<Boundary>, String> {
    let exits = capacity::selective_exits(program, input)?;
    let mut rows = vec![Boundary::default(); input.ops.len()];
    let mut forward = vec![false; rows.len()];
    let sites = program
        .bodies
        .iter()
        .flat_map(|f| f.insts.iter().zip(&f.live_in));
    for (offset, (inst, &live)) in sites.enumerate() {
        let i = offset + 1;
        let op = &input.ops[i];
        let mut flags = 0;
        if op.flags & ENTRY != 0 || !forward[i] {
            flags |= RESET;
        }
        // IterNext only writes dst on one edge. The liveness def set
        // deliberately omits it. Never use that omission as a proof.
        if matches!(inst.op, DecodedOp::IterNext { .. }) {
            flags |= CUT;
        } else if exits[i] {
            // This marks an *eligible* normal continuation only. Any
            // nonlocal exit remains owned by the ordinary operation.
            flags |= if op.next == [i + 1, 0] { BRIDGE } else { CUT };
        }
        for j in op.next {
            if j > i {
                forward[j] = true;
            }
        }
        rows[i] = Boundary {
            owner: op.owner,
            next: op.next,
            flags,
            live,
            defs: op.defs,
        };
    }
    for &(target, _) in &input.handlers {
        rows[target].flags |= RESET;
    }
    Ok(rows)
}

fn request(ibc: &[u8], rows: &[Boundary]) -> Vec<u8> {
    let mut bytes = b"IXP\x01".to_vec();
    bytes.extend((rows.len() as u32).to_le_bytes());
    bytes.resize(HEADER, 0);
    for r in rows {
        for word in [r.owner, r.next[0], r.next[1]] {
            bytes.extend((word as u32).to_le_bytes());
        }
        bytes.extend(r.flags.to_le_bytes());
        for regs in [r.live, r.defs] {
            for word in regs.words() {
                bytes.extend(word.to_le_bytes());
            }
        }
    }
    let seal = Sha256::new()
        .chain_update(Sha256::digest(ibc))
        .chain_update(&bytes)
        .finalize();
    bytes[36..HEADER].copy_from_slice(&seal);
    bytes
}

// Check the exact fixed point independently. Start with every slot
// current and eliminate claims that fail on any incoming edge. A
// locally consistent solution alone could drop work on a cycle.
fn obligations(rows: &[Boundary]) -> Vec<RegSet> {
    let mut current: Vec<_> = rows
        .iter()
        .map(|r| {
            if r.flags & RESET == 0 {
                r.live
            } else {
                RegSet::EMPTY
            }
        })
        .collect();
    let mut queue: VecDeque<_> = (1..rows.len()).collect();
    let mut queued = vec![true; rows.len()];
    while let Some(i) = queue.pop_front() {
        queued[i] = false;
        let r = rows[i];
        let kept = if r.flags & CUT != 0 {
            RegSet::EMPTY
        } else if r.flags & BRIDGE != 0 {
            r.live
        } else {
            current[i]
        }
        .difference(r.defs);
        for j in r.next {
            let next = current[j].intersect(kept);
            if current[j] != next {
                current[j] = next;
                if !queued[j] {
                    queue.push_back(j);
                    queued[j] = true;
                }
            }
        }
    }
    rows.iter()
        .zip(current)
        .map(|(r, current)| r.live.difference(current))
        .collect()
}

fn validate(rows: &[Boundary], input: &[u8], reply: &[u8]) -> Result<(), String> {
    if reply.len() != HEADER + 32 * rows.len() || input[..HEADER] != reply[..HEADER] {
        return Err("wrong publication reply size or identity".into());
    }
    let mut words = reply[HEADER..].as_chunks::<8>().0.iter();
    for (i, required) in obligations(rows).iter().enumerate() {
        for word in required.words() {
            if words.next() != Some(&word.to_le_bytes()) {
                return Err(format!("wrong publication mask at {i}"));
            }
        }
    }
    Ok(())
}

pub fn run(program: &Program, input: &Input, ibc: &[u8], emit: bool) -> Result<(), String> {
    let rows = boundaries(program, input)?;
    let message = request(ibc, &rows);
    if emit {
        return std::io::stdout()
            .lock()
            .write_all(&message)
            .map_err(|e| e.to_string());
    }
    let mut reply = Vec::new();
    std::io::stdin()
        .lock()
        .take((HEADER + 32 * rows.len() + 1) as u64)
        .read_to_end(&mut reply)
        .map_err(|e| e.to_string())?;
    validate(&rows, &message, &reply)?;
    println!("{} verified publication masks", rows.len() - 1);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::tests::worker;

    fn regs(ids: &[u8]) -> RegSet {
        let mut set = RegSet::EMPTY;
        for &id in ids {
            set.insert(id);
        }
        set
    }

    fn example() -> Vec<Boundary> {
        let site = |flags, first, second, defs: &[u8]| Boundary {
            owner: 1,
            flags,
            next: [first, second],
            live: regs(&[0, 1, 2, 63, 255]),
            defs: regs(defs),
        };
        let mut rows = vec![
            Boundary::default(),
            site(RESET | BRIDGE, 2, 0, &[1]),
            site(0, 3, 4, &[]),
            site(0, 5, 0, &[2]),
            site(BRIDGE, 5, 0, &[0]),
            site(0, 6, 7, &[]),
            site(0, 5, 0, &[255]),
            site(BRIDGE, 8, 0, &[1]),
            site(CUT, 9, 0, &[]),
            site(0, 0, 0, &[]),
            site(RESET, 0, 0, &[]),
        ];
        rows[7].live.remove(2);
        rows
    }

    #[test]
    fn kill_on_either_arm_each_iteration_and_reuse() {
        let rows = example();
        let masks = obligations(&rows);
        assert_eq!(masks[1], rows[1].live);
        assert_eq!(masks[2], regs(&[1]));
        assert_eq!(masks[5], regs(&[0, 1, 2, 255]));
        // r1 can supply an exception handler with the old destination.
        // Success instead owes the result, and r2 has gone out of scope.
        assert_eq!(masks[7], regs(&[0, 1, 255]));
        assert_eq!(masks[8], regs(&[1, 2]));
        assert_eq!(masks[9], rows[9].live);
        assert_eq!(masks[10], rows[10].live);
    }

    #[test]
    fn reject_even_one_bad_slot_or_wrong_identity() {
        let rows = example();
        let bytes = request(b"a", &rows);
        let mut reply = bytes[..HEADER].to_owned();
        for mask in obligations(&rows) {
            for word in mask.words() {
                reply.extend(word.to_le_bytes());
            }
        }
        validate(&rows, &bytes, &reply).unwrap();
        assert!(validate(&rows, &request(b"b", &rows), &reply).is_err());
        assert!(validate(&rows, &bytes, &reply[1..]).is_err());
        for i in [
            0,
            HEADER,
            HEADER + 5 * 32 + 31,
            HEADER + 7 * 32,
            reply.len() - 1,
        ] {
            reply[i] ^= 0x80;
            assert!(validate(&rows, &bytes, &reply).is_err());
            reply[i] ^= 0x80;
        }
        reply.push(0);
        assert!(validate(&rows, &bytes, &reply).is_err());
    }

    #[test]
    fn catch_targets_and_entries_start_fresh() {
        use ibex_compile::{CompileOptions, compile_source};
        let bytes = compile_source(
            "function test(x, f) { try { x = f(x); } catch (e) { return x + e; } return x; }
             function read(xs) { for (let v of xs) { test(v, read); } }
             test(2, y => { throw y; });",
            &CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let p = Program::analyze(&view, None).unwrap();
        let input = Input::from_program(&p, None).unwrap();
        let rows = boundaries(&p, &input).unwrap();
        let mut iterators = 0;
        for (inst, r) in p.bodies.iter().flat_map(|f| &f.insts).zip(&rows[1..]) {
            if matches!(inst.op, DecodedOp::IterNext { .. }) {
                assert_ne!(r.flags & CUT, 0);
                iterators += 1;
            }
        }
        assert!(iterators > 0);
        assert!(!input.handlers.is_empty());
        for &(target, _) in &input.handlers {
            assert_ne!(rows[target].flags & RESET, 0);
        }
        for (r, op) in rows.iter().zip(&input.ops) {
            if op.flags & ENTRY != 0 {
                assert_ne!(r.flags & RESET, 0);
            }
        }
        assert!(rows.iter().zip(&input.ops).any(|(r, op)| {
            r.flags & BRIDGE != 0 && !op.handlers.is_empty() && !r.defs.is_empty()
        }));
    }

    #[test]
    #[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
    fn worker_checks_edges_resets_and_the_complete_message() {
        let rows = example();
        let bytes = request(b"a", &rows);
        validate(&rows, &bytes, &worker(&bytes, true)).unwrap();
        for (row, word, value) in [
            (0, 4, 1),      // sentinel
            (1, 3, BRIDGE), // no reset
            (2, 0, 2),      // foreign window
            (2, 1, rows.len() as u32),
            (2, 3, BRIDGE), // ambiguous ordinary return
            (4, 3, CUT | BRIDGE),
            (10, 1, 10), // disconnected cycle with reset removed below
        ] {
            let mut bad = bytes.clone();
            let i = HEADER + 80 * row + 4 * word;
            bad[i..i + 4].copy_from_slice(&value.to_le_bytes());
            if row == 10 {
                bad[HEADER + 80 * row + 12] = 0;
            }
            worker(&bad, false);
        }
        worker(&bytes[..bytes.len() - 1], false);
        let mut extra = bytes;
        extra.push(0);
        worker(&extra, false);
    }
}
