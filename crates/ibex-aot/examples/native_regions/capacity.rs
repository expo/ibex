//! @ref LLP 0037.000.001#5-recover-exactly-once — a bound is permission to check once,
//! never permission to advance a frame or subtract unspent fuel.
use crate::{Input, Program, schema::HEADER};
use ibex_aot::{
    analyze::DecodedOp::{Ret, RetUndef},
    program::{CallSite, Effects},
};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

const LEVELS: usize = 5;
const LIMIT: u32 = 1 << 30; // any saturated row is unusable
const EXIT: u32 = 0;
const ADVANCE: u32 = 1;
const RETURN: u32 = 2;
const GUEST: u32 = 3;
type Step = [u32; 5];
type Room = [u32; 4];

fn steps(program: &Program, input: &Input) -> Result<Vec<Step>, String> {
    let mut entries = vec![0u32; input.functions];
    for (i, op) in input.ops.iter().enumerate().skip(1) {
        if op.flags & crate::input::ENTRY != 0 {
            entries[op.owner] = i as u32;
        }
    }
    let mut out = vec![[0; 5]];
    for body in &program.bodies {
        for inst in &body.insts {
            let i = out.len();
            let op = &input.ops[i];
            let [first, second] = op.next.map(|k| k as u32);
            let (_, fast) = Effects::of(inst);
            // Only the guarded branch. In particular, a property access
            // must miss before calling a getter. An exit never rejoins.
            let step = if matches!(inst.op, Ret(_) | RetUndef) {
                [RETURN, 0, 0, 0, 0]
            } else if op.callee != 0 {
                let entry = entries[op.callee];
                // TRY_CALL_CLOSURE copies every actual argument even if
                // the child uses fewer registers than its caller supplies.
                let argc = CallSite::at(inst).ok_or("callee at non-call")?.args.len();
                let regs = u32::from(program.bodies[op.callee - 1].meta.num_regs).max(argc as u32);
                if entry == 0 || first as usize <= i || second != 0 || regs > 256 {
                    return Err(format!("invalid guest continuation at {i}"));
                }
                [GUEST, first, 0, entry, regs]
            } else if fast.allocates
                || fast.collects
                || fast.publishes
                || fast.calls
                || fast.throws
                || (fast.suspends && !inst.op.jump_target().is_some_and(|pc| pc <= inst.pc))
            {
                [EXIT, 0, 0, 0, 0]
            } else {
                [ADVANCE, first, second, 0, 0]
            };
            out.push(step);
        }
    }
    Ok(out)
}

fn request(ibc: &[u8], steps: &[Step]) -> Vec<u8> {
    let mut bytes = b"IXS\x01".to_vec();
    bytes.extend((steps.len() as u32).to_le_bytes());
    bytes.extend((LEVELS as u32).to_le_bytes());
    bytes.resize(HEADER, 0);
    for word in steps.iter().flatten() {
        bytes.extend(word.to_le_bytes());
    }
    let seal = Sha256::new()
        .chain_update(Sha256::digest(ibc))
        .chain_update(&bytes)
        .finalize();
    bytes[36..HEADER].copy_from_slice(&seal);
    bytes
}

// Check every dependency before using it. The frontier of zero remaining
// calls is a normal intra-function graph with exits at all guest calls.
// The last component is 1 + the longest *returning* path, or zero if none.
fn validate(steps: &[Step], input: &[u8], reply: &[u8]) -> Result<(), String> {
    let n = steps.len();
    if reply.len() != HEADER + LEVELS * n * 16 || input[..HEADER] != reply[..HEADER] {
        return Err("wrong capacity reply size or identity".into());
    }
    let read = |depth: usize, i: usize| -> Room {
        let start = HEADER + (depth * n + i) * 16;
        std::array::from_fn(|j| {
            let off = start + 4 * j;
            u32::from_le_bytes(reply[off..off + 4].try_into().unwrap())
        })
    };
    for depth in 0..LEVELS {
        for (i, &[kind, left, right, callee, regs]) in steps.iter().enumerate().rev() {
            let mut required = [0; 4];
            match kind {
                EXIT => {}
                ADVANCE => {
                    for next in [left, right]
                        .map(|j| j as usize)
                        .into_iter()
                        .filter(|&j| j != 0)
                    {
                        if next <= i {
                            required[0] = required[0].max(1);
                        } else {
                            let edge = read(depth, next);
                            for (value, cost) in required.iter_mut().zip(edge) {
                                *value = (*value).max(cost);
                            }
                        }
                    }
                }
                RETURN => required[3] = 1,
                GUEST if depth == 0 => {}
                GUEST => {
                    let [fuel, frames, slots, normal] = read(depth - 1, callee as usize);
                    required = [fuel + 1, frames + 1, slots + regs, 0];
                    if let Some(return_cost) = normal.checked_sub(1) {
                        let tail = read(depth, left as usize);
                        required[0] = required[0].max(1 + return_cost + tail[0]);
                        required[1] = required[1].max(tail[1]);
                        required[2] = required[2].max(tail[2]);
                        if tail[3] > 0 {
                            required[3] = 1 + return_cost + tail[3];
                        }
                    }
                }
                _ => unreachable!(),
            }
            if read(depth, i) != required.map(|v| v.min(LIMIT)) {
                return Err(format!(
                    "incorrect region bound at operation {i}, depth {depth}"
                ));
            }
        }
    }
    Ok(())
}

pub fn run(program: &Program, input: &Input, ibc: &[u8], emit: bool) -> Result<(), String> {
    let graph = steps(program, input)?;
    let message = request(ibc, &graph);
    if emit {
        return std::io::stdout()
            .lock()
            .write_all(&message)
            .map_err(|e| e.to_string());
    }
    let mut reply = Vec::new();
    std::io::stdin()
        .lock()
        .take((HEADER + graph.len() * LEVELS * 16 + 1) as u64)
        .read_to_end(&mut reply)
        .map_err(|e| e.to_string())?;
    validate(&graph, &message, &reply)?;
    println!(
        "{} operations, {LEVELS} verified capacity levels",
        graph.len() - 1
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::tests::worker;

    const STOP: Step = [EXIT, 0, 0, 0, 0];
    const RET: Step = [RETURN, 0, 0, 0, 0];

    fn solve(steps: &[Step]) -> Vec<Room> {
        let bytes = request(b"test", steps);
        let result = worker(&bytes, true);
        validate(steps, &bytes, &result).unwrap();
        result[HEADER..]
            .as_chunks::<16>()
            .0
            .iter()
            .map(|record| {
                let words = record.as_chunks::<4>().0;
                std::array::from_fn(|i| u32::from_le_bytes(words[i]))
            })
            .collect()
    }

    #[test]
    fn charge_all_passed_arguments_even_when_unused() {
        use ibex_aot::PgoFeedback;
        use ibex_compile::{CompileOptions, compile_source};
        let ibc = compile_source(
            "function id(x){return x}
             function invoke(f,y){return f(y, y, y, y, y)}
             invoke(id, 42);",
            &CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&ibc).unwrap();
        let p = Program::analyze(&view, None).unwrap();
        let find = |n| p.bodies.iter().find(|f| f.meta.num_params == n).unwrap();
        let (child, caller) = (find(1), find(2));
        assert!(child.meta.num_regs < 5);
        let call = &p.functions[caller.fn_id as usize].calls[0];
        let inst = &caller.insts[call.index];
        let key = (caller.fn_id, (inst.pc + inst.len - 1) as u32);
        let profile = PgoFeedback {
            module_hash: p.digest,
            mono_calls: [(key, (child.fn_id, 1))].into(),
            ..Default::default()
        };
        let trained = Program::analyze(&view, Some(&profile)).unwrap();
        let input = Input::from_program(&trained, None).unwrap();
        let at = input
            .ops
            .iter()
            .position(|op| op.owner == caller.fn_id as usize + 1 && op.pc == inst.pc)
            .unwrap();
        let row = steps(&trained, &input).unwrap()[at];
        assert_eq!((row[0], row[4]), (GUEST, 5));
        let cold = Input::from_program(&p, None).unwrap();
        assert_eq!(steps(&p, &cold).unwrap()[at], STOP);
    }

    #[test]
    fn reject_changed_reply_without_a_worker() {
        let steps = [STOP, RET];
        let bytes = request(b"test", &steps);
        let mut reply = bytes[..HEADER].to_owned();
        for _ in 0..LEVELS {
            reply.extend([0; 28]);
            reply.extend(1u32.to_le_bytes());
        }
        validate(&steps, &bytes, &reply).unwrap();
        assert!(validate(&steps, &request(b"other", &steps), &reply).is_err());
        for at in (HEADER..reply.len()).step_by(4) {
            reply[at] ^= 1;
            assert!(validate(&steps, &bytes, &reply).is_err());
            reply[at] ^= 1;
        }
        assert!(validate(&steps, &bytes, &reply[..reply.len() - 1]).is_err());
        reply.push(0);
        assert!(validate(&steps, &bytes, &reply).is_err());
    }

    #[test]
    #[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
    fn zero_cost_return_reuses_space_but_adds_entry_ticks() {
        let steps = [
            STOP,
            [GUEST, 2, 0, 4, 8],
            [GUEST, 3, 0, 5, 14],
            RET,
            RET,
            [GUEST, 6, 0, 4, 2],
            RET,
        ];
        let reply = solve(&steps);
        let row = |d: usize| reply[d * steps.len() + 1];
        assert_eq!(row(0), [0; 4]);
        assert_eq!(row(1), [2, 1, 14, 0]);
        assert_eq!(row(2), [3, 2, 16, 4]);
        // A nested exit never reaches the larger sibling.
        let mut miss = steps;
        miss[4] = STOP;
        assert_eq!(solve(&miss)[2 * steps.len() + 1], [1, 1, 8, 0]);
    }

    #[test]
    #[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
    fn distinguish_recursive_exit_from_shorter_normal_return() {
        // The child can return immediately, take its own self-edge
        // or call itself. Only a normal return can run the suffix.
        let steps = [
            STOP,
            [GUEST, 2, 0, 4, 5],
            [GUEST, 3, 0, 8, 17],
            RET,
            [ADVANCE, 5, 7, 0, 0],
            [ADVANCE, 5, 6, 0, 0],
            [GUEST, 7, 0, 4, 5],
            RET,
            RET,
        ];
        let reply = solve(&steps);
        let row = |d: usize, i: usize| reply[d * steps.len() + i];
        assert_eq!(row(0, 5), [1, 0, 0, 0]);
        assert_eq!(row(0, 4), [1, 0, 0, 1]);
        assert_eq!(row(1, 1), [2, 1, 17, 3]);
        assert_eq!(row(4, 1), [5, 4, 20, 6]);
        assert_eq!(row(4, 4), [5, 4, 20, 5]);
    }

    #[test]
    #[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
    fn a_large_recursive_bound_saturates_instead_of_wrapping() {
        let mut graph = vec![STOP, [ADVANCE, 2, 202, 0, 0]];
        graph.extend((2..202).map(|i| [GUEST, i + 1, 0, 1, 64]));
        graph.push(RET);
        let table = solve(&graph);
        assert_eq!(table[3 * graph.len() + 1], [8_040_200, 3, 192, 8_040_201]);
        assert_eq!(table[4 * graph.len() + 1], [LIMIT, 4, 256, LIMIT]);
    }

    #[test]
    #[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
    fn reject_unbounded_input_indices() {
        for step in [
            [ADVANCE, 3, 0, 0, 0],
            [GUEST, 2, 0, 0, 3],
            [GUEST, 1, 0, 1, 2],
            [GUEST, 2, 0, 1, 257],
            [4, 0, 0, 0, 0],
        ] {
            worker(&request(b"test", &[STOP, step, RET]), false);
        }
        for (index, word) in [(0, 0u32), (1, u32::MAX), (2, 0), (2, 9), (3, 1)] {
            let mut q = request(b"test", &[STOP, RET]);
            q[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
            worker(&q, false);
        }
    }
}
