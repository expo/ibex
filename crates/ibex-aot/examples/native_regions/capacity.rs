//! @ref LLP 0037.000.001#5-recover-exactly-once — a bound is permission to check once,
//! never permission to advance a frame or subtract unspent fuel.
use crate::{Input, Program, schema::HEADER};
use ibex_aot::{
    analyze::DecodedOp::{
        CallProp1, InstanceOf, NewCell, NewRestArray, RequireObject, Ret, RetUndef,
    },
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
const REQUIRE: u32 = 4;
const CELL: u32 = 5;
const REST: u32 = 6;
const INTRINSIC: u32 = 7;
const INSTANCE: u32 = 8;

type Step = [u32; 5];
type Room = [u32; 4];

#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
pub enum Policy {
    Capacity = 1,
    Reserve = 2,
    Selective = 3,
}

impl Policy {
    pub fn parse(flag: &std::ffi::OsStr) -> Option<Self> {
        match flag.to_str()? {
            "--capacity" => Some(Self::Capacity),
            "--reserve" => Some(Self::Reserve),
            "--selective" => Some(Self::Selective),
            _ => None,
        }
    }
}

fn steps(program: &Program, input: &Input, policy: Policy) -> Result<Vec<Step>, String> {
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
            let local = match inst.op {
                RequireObject { .. } => Some(REQUIRE),
                NewCell { .. } => Some(CELL),
                NewRestArray { .. } => Some(REST),
                // @ref LLP 0037.000.001#25-select-children-before-entry — a
                // guarded fast branch only. Prefer a predicted guest below.
                CallProp1 { .. } if policy == Policy::Selective => Some(INTRINSIC),
                InstanceOf { .. } if policy == Policy::Selective => Some(INSTANCE),
                _ => None,
            };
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
            } else if policy != Policy::Capacity
                && first as usize == i + 1
                && second == 0
                && let Some(kind) = local
            {
                // @ref LLP 0037.000.001#24-bound-committed-allocations — only
                // the successful branch. A guard miss precedes all writes.
                [kind, first, 0, 0, 0]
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

pub(super) fn selective_exits(program: &Program, input: &Input) -> Result<Vec<bool>, String> {
    Ok(steps(program, input, Policy::Selective)?
        .iter()
        .map(|step| step[0] == EXIT)
        .collect())
}

fn request(ibc: &[u8], steps: &[Step], policy: Policy) -> Vec<u8> {
    let mut bytes = b"IXS".to_vec();
    bytes.push(policy as u8);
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

fn payload_size(n: usize, version: u8) -> usize {
    let tables = if version >= Policy::Reserve as u8 {
        2
    } else {
        1
    };
    tables * LEVELS * n * size_of::<Room>()
}

// Check every dependency before using it. The frontier of zero remaining
// calls is a normal intra-function graph with exits at all guest calls.
// The last component is 1 + the longest *returning* path, or zero if none.
fn validate(steps: &[Step], input: &[u8], reply: &[u8]) -> Result<(), String> {
    let n = steps.len();
    let size = LEVELS * n * size_of::<Room>();
    if reply.len() != HEADER + payload_size(n, input[3]) || input[..HEADER] != reply[..HEADER] {
        return Err("wrong capacity reply size or identity".into());
    }
    for (index, table) in reply[HEADER..].chunks_exact(size).enumerate() {
        validate_table(
            steps,
            table,
            index == 1,
            input[3] == Policy::Selective as u8,
        )?;
    }
    Ok(())
}

// An independent recurrence in Rust. The second table counts bytes,
// with the same stack maxima and a separate biased returning cost.
fn validate_table(
    steps: &[Step],
    table: &[u8],
    nursery: bool,
    selective: bool,
) -> Result<(), String> {
    let n = steps.len();
    let entry = u32::from(!nursery);
    let read = |depth: usize, i: usize| -> Room {
        let start = (depth * n + i) * 16;
        std::array::from_fn(|j| {
            let off = start + 4 * j;
            u32::from_le_bytes(table[off..off + 4].try_into().unwrap())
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
                            required[0] = required[0].max(entry);
                        } else {
                            let edge = read(depth, next);
                            for (value, cost) in required.iter_mut().zip(edge) {
                                *value = (*value).max(cost);
                            }
                        }
                    }
                }
                REQUIRE | CELL | REST | INTRINSIC | INSTANCE => {
                    let amount = match (nursery, kind) {
                        (true, CELL) => 16,
                        (true, REST) => 48,
                        _ => 0,
                    };
                    required = read(depth, left as usize);
                    required[0] += amount;
                    if required[3] != 0 {
                        required[3] += amount;
                    }
                }
                RETURN => required[3] = 1,
                GUEST if depth == 0 => {}
                GUEST => {
                    let [cost, frames, slots, normal] = read(depth - 1, callee as usize);
                    // A zero returning bound lets us decline the child
                    // before dispatch. The parent's tail may still exit.
                    if !selective || normal != 0 {
                        required = [cost + entry, frames + 1, slots + regs, 0];
                    }
                    if normal != 0 {
                        let prefix = if normal >= LIMIT {
                            LIMIT
                        } else {
                            normal - 1 + entry
                        };
                        let tail = read(depth, left as usize);
                        required[0] = required[0].max(prefix + tail[0]);
                        required[1] = required[1].max(tail[1]);
                        required[2] = required[2].max(tail[2]);
                        if tail[3] > 0 {
                            required[3] = prefix + tail[3];
                        }
                    }
                }
                _ => unreachable!(),
            }
            if read(depth, i) != required.map(|v| v.min(LIMIT)) {
                return Err(format!(
                    "incorrect region bound at operation {i}, depth {depth}, nursery={nursery}"
                ));
            }
        }
    }
    Ok(())
}

pub fn run(
    program: &Program,
    input: &Input,
    ibc: &[u8],
    emit: bool,
    policy: Policy,
) -> Result<(), String> {
    let graph = steps(program, input, policy)?;
    let message = request(ibc, &graph, policy);
    if emit {
        return std::io::stdout()
            .lock()
            .write_all(&message)
            .map_err(|e| e.to_string());
    }
    let mut reply = Vec::new();
    std::io::stdin()
        .lock()
        .take((HEADER + payload_size(graph.len(), message[3]) + 1) as u64)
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
        solve_for(steps, Policy::Capacity)
    }

    fn solve_for(steps: &[Step], policy: Policy) -> Vec<Room> {
        let bytes = request(b"test", steps, policy);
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
        let row = steps(&trained, &input, Policy::Capacity).unwrap()[at];
        assert_eq!((row[0], row[4]), (GUEST, 5));
        let cold = Input::from_program(&p, None).unwrap();
        assert_eq!(steps(&p, &cold, Policy::Capacity).unwrap()[at], STOP);
    }

    #[test]
    fn reject_changed_reply_without_a_worker() {
        let steps = [STOP, RET];
        let bytes = request(b"test", &steps, Policy::Capacity);
        let mut reply = bytes[..HEADER].to_owned();
        for _ in 0..LEVELS {
            reply.extend([0; 28]);
            reply.extend(1u32.to_le_bytes());
        }
        validate(&steps, &bytes, &reply).unwrap();
        assert!(validate(&steps, &request(b"other", &steps, Policy::Capacity), &reply).is_err());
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
            worker(
                &request(b"test", &[STOP, step, RET], Policy::Capacity),
                false,
            );
        }
        for (index, word) in [(0, 0u32), (1, u32::MAX), (2, 0), (2, 9), (3, 1)] {
            let mut q = request(b"test", &[STOP, RET], Policy::Capacity);
            q[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
            worker(&q, false);
        }
    }

    #[test]
    #[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
    fn nursery_carries_only_returning_bytes_into_the_suffix() {
        // A child can allocate 96 and exit, or allocate 16 and return.
        // The parent then spends 48 and returns. None of the paths costs 144.
        let graph = [
            STOP,
            [GUEST, 2, 0, 4, 8],
            [REST, 3, 0, 0, 0],
            RET,
            [ADVANCE, 5, 7, 0, 0],
            [CELL, 6, 0, 0, 0],
            RET,
            [REST, 8, 0, 0, 0],
            [REST, 9, 0, 0, 0],
            STOP,
        ];
        let message = request(b"test", &graph, Policy::Reserve);
        let mut result = worker(&message, true);
        validate(&graph, &message, &result).unwrap();
        let at =
            |table: usize, level: usize| HEADER + 16 * ((table * LEVELS + level) * graph.len() + 1);
        for (start, expected) in [
            (at(1, 0), [0u32; 4]),
            (at(0, 1), [1, 1, 8, 2]),
            (at(1, 1), [96, 1, 8, 65]),
        ] {
            for (i, value) in expected.into_iter().enumerate() {
                let j = start + 4 * i;
                assert_eq!(result[j..j + 4], value.to_le_bytes());
                result[j] ^= 1;
                assert!(validate(&graph, &message, &result).is_err());
                result[j] ^= 1;
            }
        }
        worker(&request(b"test", &graph, Policy::Capacity), false);
        result.pop();
        assert!(validate(&graph, &message, &result).is_err());
    }

    #[test]
    #[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
    fn allocations_must_have_a_single_fallthrough() {
        for step in [
            [CELL, 1, 0, 0, 0],
            [REST, 2, 2, 0, 0],
            [CELL, 2, 0, 1, 0],
            [REQUIRE, 2, 0, 0, 1],
            [7, 2, 0, 0, 0],
        ] {
            worker(
                &request(b"test", &[STOP, step, RET], Policy::Reserve),
                false,
            );
        }
        let chain = [
            STOP,
            [REQUIRE, 2, 0, 0, 0],
            [REST, 3, 0, 0, 0],
            [ADVANCE, 1, 0, 0, 0],
        ];
        let message = request(b"test", &chain, Policy::Reserve);
        let reply = worker(&message, true);
        validate(&chain, &message, &reply).unwrap();
        let second = HEADER + chain.len() * LEVELS * 16;
        assert_eq!(reply[HEADER + 16..HEADER + 20], 1u32.to_le_bytes());
        assert_eq!(reply[second + 16..second + 20], 48u32.to_le_bytes());
        assert_eq!(reply[second + 28..second + 32], 0u32.to_le_bytes());
    }

    #[test]
    fn local_guards_need_an_immediate_continuation() {
        let ibc = ibex_compile::compile_source(
            "function check(o, x, k) { return o.inspect(x) && x instanceof k; }
             check({inspect: Array.isArray}, [], Array);",
            &ibex_compile::CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&ibc).unwrap();
        let program = Program::analyze(&view, None).unwrap();
        let input = Input::from_program(&program, None).unwrap();
        let original = steps(&program, &input, Policy::Reserve).unwrap();
        let guarded = steps(&program, &input, Policy::Selective).unwrap();
        for kind in [INTRINSIC, INSTANCE] {
            let i = guarded.iter().position(|s| s[0] == kind).unwrap();
            assert_eq!(original[i], STOP);
            assert_eq!(guarded[i], [kind, i as u32 + 1, 0, 0, 0]);
        }
    }

    #[test]
    #[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
    fn skip_only_a_nonreturning_child_at_this_depth() {
        // At depth one the middle child cannot cross its own call.
        // At two the child may return, so the parent must allow the
        // child's allocating exit even though the parent never returns.
        let graph = [
            STOP,
            [GUEST, 2, 0, 3, 5],
            STOP,
            [INTRINSIC, 4, 0, 0, 0],
            [GUEST, 5, 0, 6, 7],
            RET,
            [INSTANCE, 7, 0, 0, 0],
            [ADVANCE, 8, 9, 0, 0],
            RET,
            [REST, 10, 0, 0, 0],
            STOP,
        ];
        let n = graph.len();
        let v = solve_for(&graph, Policy::Selective);
        assert_eq!(v[n + 1], [0; 4]);
        assert_eq!(v[(LEVELS + 1) * n + 1], [0; 4]);
        assert_eq!(v[2 * n + 1], [2, 2, 12, 0]);
        assert_eq!(v[(LEVELS + 2) * n + 1], [48, 2, 12, 0]);
        assert_eq!(v[(LEVELS + 1) * n + 3], [48, 1, 7, 1]);
        for kind in [INTRINSIC, INSTANCE] {
            let bad = [STOP, [kind, 3, 0, 0, 0], RET, RET];
            worker(&request(b"test", &bad, Policy::Selective), false);
            let ext = [STOP, [kind, 2, 0, 0, 0], RET];
            worker(&request(b"test", &ext, Policy::Reserve), false);
        }
    }
}
