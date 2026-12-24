//! @ref LLP 0037.000.001#5-recover-exactly-once — exercise a reused destination and reject changed plans.
use super::*;
use ibex_aot::PgoFeedback;
use ibex_compile::{CompileOptions, compile_source};
use std::io::Write;
use std::process::{Command, Stdio};

fn example(callee: Option<&str>) -> (Program, Input, Vec<u8>) {
    let src = format!(
        "function target(o) {{ {} }}
         function read(o, b, call) {{
             let x = o.x;
             if (b) b = false;
             call(o, b);
             return x + o.x;
         }}
         function loop(o, step) {{
             let n = 0;
             try {{ while (n < 5) {{ n = step(o, n); n += o.x; }} }}
             catch (e) {{ n += e.v; }} finally {{ n += 1; }}
             return n;
         }}
         let obj = {{x:4}};
         read(obj, true, target);
         loop(obj, (o,n) => {{throw {{v:7}}}});",
        callee.unwrap_or("return o")
    );
    let ibc = compile_source(
        &src,
        &CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap();
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let mut p = Program::analyze(&view, None).unwrap();
    if callee.is_some() {
        let by_arity = |n| p.bodies.iter().find(|f| f.meta.num_params == n).unwrap();
        let caller = by_arity(3);
        let call = &p.functions[caller.fn_id as usize].calls[0];
        let op = &caller.insts[call.index];
        let key = (caller.fn_id, (op.pc + op.len - 1) as u32);
        let profile = PgoFeedback {
            module_hash: p.digest,
            mono_calls: [(key, (by_arity(1).fn_id, 1))].into(),
            ..Default::default()
        };
        p = Program::analyze(&view, Some(&profile)).unwrap();
    }
    let input = Input::from_program(&p, None).unwrap();
    let request = input.encode(&ibc);
    (p, input, request)
}

#[test]
fn every_path_must_preserve_the_source_and_its_registers() {
    for (body, crosses) in [
        (None, false),
        (Some("o.x = 9"), false),
        (Some("return o"), true),
    ] {
        let (p, mut input, _) = example(body);
        let caller = p.bodies.iter().find(|f| f.meta.num_params == 3).unwrap();
        let owner = caller.fn_id as usize + 1;
        let mut reads = input
            .ops
            .iter()
            .enumerate()
            .filter_map(|(i, op)| (op.owner == owner && op.reads != 0).then_some(i));
        let first = reads.next().unwrap();
        let last = reads.next().unwrap();
        let query = |t: &Input| Paths::new(t).available(t, &effects(t), last);
        assert_eq!(query(&input), crosses.then_some((first, 3)));
        if crosses {
            let call = input
                .ops
                .iter()
                .position(|op| op.owner == owner && op.callee != 0)
                .unwrap();
            let op = &input.ops[first];
            for reg in [op.base, op.dst] {
                input.ops[call].defs.insert(reg);
                assert_eq!(query(&input), None);
                input.ops[call].defs.remove(reg);
            }
            // One arm of the diamond now runs an opaque operation.
            input.ops[call - 1].writes = u8::MAX;
            assert_eq!(query(&input), None);
        }
    }
}

pub(crate) fn worker(request: &[u8], ok: bool) -> Vec<u8> {
    let mut child = Command::new(std::env::var_os("IBEX_LASER_PLANNER").unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(request).unwrap();
    let result = child.wait_with_output().unwrap();
    assert_eq!(result.status.success(), ok);
    if !ok {
        assert!(result.stdout.is_empty());
    }
    result.stdout
}

#[test]
#[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
fn check_real_plans_and_reject_corruption() {
    for (body, crosses) in [(None, 0), (Some("o.x = 9"), 0), (Some("return o"), 1)] {
        let (p, input, request) = example(body);
        let mut bytes = worker(&request, true);
        let check = |response: &[u8]| validate(&p, &input, &request, response);
        let stats = check(&bytes).unwrap();
        assert_eq!((stats.across_calls, stats.across_joins), (crosses, crosses));
        assert!(stats.backedges > 0 && !input.handlers.is_empty());
        // The call overwrites n on normal return. A throw must preserve the
        // old n because catch reads it, even if the caller is suspended.
        let (call, dst) = input
            .ops
            .iter()
            .enumerate()
            .find_map(|(i, op)| {
                if op.handlers.is_empty() {
                    return None;
                }
                let f = &p.bodies[op.owner - 1];
                let inst = &f.insts[f.pc_to_idx[&op.pc]];
                CallSite::at(inst).map(|site| (i, site.dst as usize))
            })
            .unwrap();
        let row = |i| HEADER + 4 * (input.functions + PLAN * i);
        let saved = row(call) + 32 + dst / 8;
        let mask = 1 << (dst % 8);
        assert_ne!(bytes[saved] & mask, 0);
        bytes[saved] ^= mask;
        assert!(check(&bytes).is_err());
        bytes[saved] ^= mask;
        // Version, digest, effect summary, sentinel, phase, successor,
        // write set, load source and crossing flags must all agree.
        let nodes = row(input.ops.len());
        let slots = nodes + 40 * input.ops.len();
        let links = slots + 4 * crate::schema::BINDING * input.graph.slots;
        assert_eq!(stats.predicted, stats.graph.results);
        assert!(stats.graph.edges > 0);
        for index in [
            0,
            16,
            52,
            HEADER + 4,
            nodes,
            nodes + call * 40 + 16,
            nodes + call * 40 + 28,
            links - 12,
            links - 8,
            links - 4,
            links,
            links + 4,
            links + 8,
            links + 12,
            row(0),
            row(call) + 64,
            row(call) + 65, // destination of the committed result
            row(call) + 68,
            row(call) + 72,
            row(call) + 76,
            row(call) + 80,
        ] {
            bytes[index] ^= 1;
            assert!(check(&bytes).is_err());
            bytes[index] ^= 1;
        }
        assert!(check(&bytes[..bytes.len() - 1]).is_err());
        bytes.push(0);
        assert!(check(&bytes).is_err());
        let mut bad = request;
        // Keep the header intact and corrupt a successor of operation one.
        bad[HEADER + 4 * 31..HEADER + 4 * 32].fill(255);
        worker(&bad, false);
    }
}

#[test]
#[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
fn recursion_missing_arguments_and_done_iterators() {
    // cycle has no concrete return. The recursive result of bounce has
    // exactly one base case, a missing actual argument. The two copies
    // of y must reach distinct formal parameters.
    let ibc = compile_source(
        "function bounce(self, x, y, absent) {
            return x ? self(self, y, y) : absent;
         }
         function cycle(k) { return k(k); }
         function unpack(xs, alt) {
            const [a, b] = xs;
            return a || b || alt;
         }
         let h = [bounce, cycle, unpack];",
        &CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap();
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let graph = Program::analyze(&view, None).unwrap();
    let by_arity = |n| {
        graph
            .bodies
            .iter()
            .find(|b| b.meta.num_params == n)
            .unwrap()
    };
    let bounce = by_arity(4);
    let cycle = by_arity(1);
    let mut pg = PgoFeedback {
        module_hash: graph.digest,
        ..Default::default()
    };
    for f in [bounce, cycle] {
        let [edge] = graph.functions[f.fn_id as usize].calls.as_slice() else {
            panic!("expected one recursive call");
        };
        if f.fn_id == bounce.fn_id {
            assert_eq!(edge.site.args.len(), 3);
            assert_eq!(edge.site.args[1], edge.site.args[2]);
        }
        let op = &f.insts[edge.index];
        pg.mono_calls
            .insert((f.fn_id, (op.pc + op.len - 1) as u32), (f.fn_id, 3));
    }
    let p = Program::analyze(&view, Some(&pg)).unwrap();
    let input = Input::from_program(&p, Some(&pg)).unwrap();
    let request = input.encode(&ibc);
    let response = worker(&request, true);
    let stats = validate(&p, &input, &request, &response).unwrap();
    assert_eq!(stats.graph.results, 2);
    let start = HEADER + 4 * (input.functions + (PLAN + 10) * input.ops.len());
    let form = |id: u32| {
        let at = start + (id as usize + 2) * 4 * crate::schema::BINDING + 8;
        u32::from_le_bytes(response[at..at + 4].try_into().unwrap())
    };
    assert_eq!(form(bounce.fn_id), crate::schema::UNDEFINED);
    assert_eq!(form(cycle.fn_id), crate::schema::ANY);

    let f = by_arity(2);
    let flow = Flow::new(&graph, f.fn_id).unwrap();
    assert!(flow.blocks().iter().any(|block| {
        let i = block.range.end - 1;
        let DecodedOp::IterNext { dst, .. } = f.insts[i].op else {
            return false;
        };
        let step = flow.step(i);
        step.input(dst) != step.output(dst)
            && block.successors[0]
                .arguments
                .iter()
                .any(|&(r, v)| r == dst && Some(v) == step.input(dst))
    }));
}

fn observed_case(body: &str) -> (Vec<u8>, Program, Input, String, String) {
    observed_call(body, "x")
}

fn observed_call(body: &str, arg: &str) -> (Vec<u8>, Program, Input, String, String) {
    observed_invocation(body, &format!("return f({arg});"))
}

pub(crate) fn observed_invocation(
    body: &str,
    invoke: &str,
) -> (Vec<u8>, Program, Input, String, String) {
    let ibc = compile_source(
        &format!(
            "function invoke(f, x) {{ {invoke} }}
                  function target(x) {{ {body} }}
                  const pair = [invoke,target];"
        ),
        &CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap();
    let header = ibex_bc::verify_module_header(&ibc).unwrap();
    let original = Program::analyze(&header, None).unwrap();
    let by_arity = |n| {
        original
            .bodies
            .iter()
            .find(|b| b.meta.num_params == n)
            .unwrap()
    };
    let caller = by_arity(2);
    let target = by_arity(1).fn_id;
    let site = &original.functions[caller.fn_id as usize].calls[0];
    let op = &caller.insts[site.index];
    let key = (caller.fn_id, (op.pc + op.len - 1) as u32);
    let pg = PgoFeedback {
        module_hash: original.digest,
        mono_calls: [(key, (target, 1))].into(),
        ..Default::default()
    };
    let p = Program::analyze(&header, Some(&pg)).unwrap();
    let input = Input::from_program(&p, Some(&pg)).unwrap();
    use sha2::{Digest, Sha256};
    let magic = format!("IXC1 {:x}", Sha256::digest(&ibc));
    let edge = format!("{} {} {target}", caller.fn_id, op.pc);
    (ibc, p, input, magic, edge)
}

#[test]
fn count_unknown_classes_and_decline_malformed_observations() {
    let (ibc, p, input, magic, edge) = observed_case("return x");
    let parse = |data: &str| crate::profile::read(&p, &input, &ibc, data, |_, _| {});
    let rows = parse(&format!("{magic}\n{edge} 995 object number\n{edge} 5 ? ?")).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][2..], [1000, 995, 0, 0, 0, 0, 0]);
    assert_eq!(rows[1][2..], [1000, 0, 0, 0, 995, 0, 0]);
    for data in [
        format!("{magic}0\n{edge} 1 null null"),
        format!("{magic}\n{edge} 3 bool"),
        format!("{magic}\n{edge} 0 ? ?"),
        format!("{magic}\n{edge} 512 bool integer"),
        format!("{magic}\n{edge} 4294967295 ? ?\n{edge} 1 ? ?"),
        format!("{magic}\n0 4294967295 0 1 null null"),
    ] {
        assert!(parse(&data).is_err());
    }
}

#[test]
#[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
fn check_once_before_entry_or_after_commit() {
    for (body, after) in [("return x", 0), ("x.mark = true; return x.value", 1)] {
        let (ibc, p, mut input, magic, edge) = observed_case(body);
        let data = format!("{magic}\n{edge} 995 object object\n{edge} 5 ? ?");
        input.graph.votes = crate::profile::read(&p, &input, &ibc, &data, |_, _| {}).unwrap();
        let request = input.encode(&ibc);
        let mut reply = worker(&request, true);
        let check = |plan: &[u8]| validate(&p, &input, &request, plan);
        let counts = check(&reply).unwrap().graph.checks;
        assert_eq!(
            (
                counts.contracts,
                counts.before,
                counts.external,
                counts.after
            ),
            (2, 1, 1, after)
        );
        let links = reply.len() - 16 * input.graph.links;
        let mut seen = 0;
        for i in (links + 8..reply.len()).step_by(16) {
            let pos = u32::from_le_bytes(reply[i..i + 4].try_into().unwrap());
            if pos == 0 {
                continue;
            }
            seen += 1;
            // Replay of the mutating target on a returned value would
            // duplicate its store. Reject a phase swap and a missing check.
            for wrong in [pos ^ 1, 0] {
                reply[i..i + 4].copy_from_slice(&wrong.to_le_bytes());
                assert!(check(&reply).is_err());
            }
            reply[i..i + 4].copy_from_slice(&pos.to_le_bytes());
        }
        assert_eq!(seen, 1 + after);
        let mut bad = request;
        let start = bad.len() - 36 * input.graph.votes.len();
        // The sum of known votes must fit in the total.
        bad[start + 8..start + 12].fill(0);
        worker(&bad, false);
    }
}

#[test]
#[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
fn require_entry_checks_even_when_all_known_callers_agree() {
    let (ibc, p, mut input, magic, edge) = observed_call("return x", "42");
    for sample in ["", "512 number number"] {
        if !sample.is_empty() {
            input.graph.votes = crate::profile::read(
                &p,
                &input,
                &ibc,
                &format!("{magic}\n{edge} {sample}"),
                |_, _| {},
            )
            .unwrap();
        }
        let request = input.encode(&ibc);
        let mut reply = worker(&request, true);
        let check = |plan: &[u8]| validate(&p, &input, &request, plan);
        let counts = check(&reply).unwrap().graph.checks;
        assert_eq!((counts.before, counts.external, counts.after), (0, 1, 0));
        let base = reply.len() - 16 * input.graph.links;
        assert_eq!(counts.resumed, 1);
        let guards: Vec<_> = (base + 12..reply.len())
            .step_by(16)
            .filter(|&i| reply[i..i + 4] != [0; 4])
            .collect();
        // The caller provides a literal. A slow callee may return
        // anything, even when every compiled exit returns a number.
        assert_eq!(guards.len(), 2);
        for i in guards {
            assert_eq!(reply[i - 4..i], [0; 4]);
            let original: [u8; 4] = reply[i..i + 4].try_into().unwrap();
            for wrong in [0u32, crate::schema::ANY, crate::schema::UNDEFINED] {
                reply[i..i + 4].copy_from_slice(&wrong.to_le_bytes());
                assert!(check(&reply).is_err());
            }
            reply[i..i + 4].copy_from_slice(&original);
            assert!(check(&reply).is_ok());
        }
    }
}

#[test]
#[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
fn require_the_whole_inferred_union_after_a_split() {
    use ibex_aot::pgo_feedback::ValueFeedback as V;
    let (ibc, p, input, _, _) = observed_call("if (x) return true; return 1", "x");
    let request = input.encode(&ibc);
    let mut reply = worker(&request, true);
    let check = |plan: &[u8]| validate(&p, &input, &request, plan);
    let checks = check(&reply).unwrap().graph.checks;
    assert_eq!((checks.external, checks.after, checks.resumed), (0, 0, 1));
    let base = reply.len() - 16 * input.graph.links;
    let mask = u32::from(V::NUMBER | V::BOOL).to_le_bytes();
    let at = (base + 12..reply.len())
        .step_by(16)
        .find(|&i| reply[i..i + 4] == mask)
        .unwrap();
    for wrong in [0, u32::from(V::NUMBER), crate::schema::ANY] {
        reply[at..at + 4].copy_from_slice(&wrong.to_le_bytes());
        assert!(check(&reply).is_err());
    }
}

#[test]
#[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
fn method_uses_the_resolved_callee_and_invalidates_prior_reads() {
    for (args, kinds) in [("", ""), ("x", " number"), ("x,x", " number number")] {
        let body =
            format!("let before = f.n; let value = f.run({args}); return before + f.n + value;");
        let (ibc, p, mut input, magic, edge) = observed_invocation("return x", &body);
        let (i, op) = input
            .ops
            .iter()
            .enumerate()
            .find(|(_, op)| op.callee != 0)
            .unwrap();
        let caller = &p.bodies[op.owner - 1];
        let site = CallSite::at(&caller.insts[caller.pc_to_idx[&op.pc]]).unwrap();
        assert_eq!(site.receiver, Some(op.base));
        assert_eq!(site.lookup.unwrap().0, op.key);
        assert_eq!(site.args.len(), kinds.split_ascii_whitespace().count());
        assert_eq!(op.writes, ibex_aot::program::Locations::ALL);
        assert_eq!(effects(&input)[op.callee], 0);
        let data = format!("{magic}\n{edge} 900 ?{kinds}");
        input.graph.votes = crate::profile::read(&p, &input, &ibc, &data, |_, _| {}).unwrap();
        let request = input.encode(&ibc);
        let mut bytes = worker(&request, true);
        let check = |plan: &[u8]| validate(&p, &input, &request, plan);
        let stats = check(&bytes).unwrap();
        assert_eq!(
            (stats.methods, stats.predicted, stats.across_calls),
            (1, 1, 0)
        );
        assert!(stats.reads >= 2);
        let at = HEADER + 4 * (input.functions + PLAN * i);
        assert_eq!((bytes[at + 64], bytes[at + 65]), (3, site.dst));
        // The target is pure, but resolving it may call a getter. A direct
        // call phase or a summary that erases that write is not valid.
        for j in [at + 64, at + 72] {
            bytes[j] ^= 2;
            assert!(check(&bytes).is_err());
            bytes[j] ^= 2;
        }
        let mut unsafe_lookup = request;
        unsafe_lookup[HEADER + 4 * (29 * i + 7)] = 0;
        worker(&unsafe_lookup, false);
    }
}

#[test]
#[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
fn check_only_live_values_on_external_loop_entry() {
    use ibex_aot::pgo_feedback::ValueFeedback as V;
    for live in [false, true] {
        let read = if live { "if (x === b) return x;" } else { "" };
        let ibc = compile_source(
            &format!(
                "function choose(n, b) {{
            let x = 1;
            while (n) {{
                {read}
                x = b ? true : 2;
                n = n - 1;
            }}
            return x;
         }}"
            ),
            &CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&ibc).unwrap();
        let program = Program::analyze(&view, None).unwrap();
        let input = Input::from_program(&program, None).unwrap();
        let request = input.encode(&ibc);
        let mut bytes = worker(&request, true);
        let check = |plan: &[u8]| validate(&program, &input, &request, plan);
        let stats = check(&bytes).unwrap();
        assert_eq!((stats.backedges, stats.predicted), (1, 0));
        let start = bytes.len() - 16 * input.graph.links;
        let masks: Vec<_> = (start + 12..bytes.len())
            .step_by(16)
            .filter(|&i| bytes[i..i + 4] != [0; 4])
            .collect();
        if !live {
            // The value is overwritten before the next read in the body.
            assert!(masks.is_empty());
            assert_eq!(stats.graph.checks.loop_checks, 0);
            continue;
        }
        assert!(!masks.is_empty());
        assert_eq!(stats.graph.checks.loop_checks, masks.len());
        let union = u32::from(V::NUMBER | V::BOOL).to_le_bytes();
        let at = *masks.iter().find(|&&i| bytes[i..i + 4] == union).unwrap();
        // A linked loop needs no extra check. A fresh entry can hold either
        // value, so check the union after a split.
        assert_eq!(bytes[at - 4..at], [0; 4]);
        for wrong in [
            0,
            u32::from(V::NUMBER),
            u32::from(V::BOOL),
            crate::schema::ANY,
        ] {
            bytes[at..at + 4].copy_from_slice(&wrong.to_le_bytes());
            assert!(check(&bytes).is_err());
        }
        bytes[at..at + 4].copy_from_slice(&union);
        assert!(check(&bytes).is_ok());
        bytes[at - 4..at].copy_from_slice(&1u32.to_le_bytes());
        assert!(check(&bytes).is_err());
    }
}

// @ref LLP 0037.000.001#17-check-values-once-at-the-producer — a check names the post-operation result.
#[test]
#[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
fn guard_a_live_producer_and_check_its_consumers() {
    use crate::{profile::definitions, schema::BINDING};
    use ibex_aot::pgo_feedback::ValueFeedback as V;
    use sha2::{Digest, Sha256};

    let ibc = compile_source(
        "function get(o) { return o.x; } get({x:null});",
        &CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap();
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let p = Program::analyze(&view, None).unwrap();
    let mut input = Input::from_program(&p, None).unwrap();
    let (i, op) = input
        .ops
        .iter()
        .enumerate()
        .find(|(_, op)| op.reads != 0)
        .unwrap();
    let owner = op.owner;
    let key = format!("{} {} {}", owner - 1, op.pc, op.dst);
    let row = format!("{key} 512 4");
    let head = format!("IXV1 {:x}\n", Sha256::digest(&ibc));
    for suffix in [
        format!("{row}\n{row}"),
        format!("{key} 0 1"),
        format!("{key} 1 3"),
        format!("{key} 512 0"),
        format!("{key} 512 16384"),
        format!("{row} extra"),
        format!("{} {} 256 512 4", owner - 1, op.pc),
        "4294967295 0 0 512 4".to_owned(),
    ] {
        assert!(definitions(&input, &ibc, &format!("{head}{suffix}")).is_err());
    }
    assert!(definitions(&input, b"other", &head).is_err());
    for (total, mask, storage) in [
        (511, V::STRING, 0),
        (512, V::NUMBER | V::NULL, 0),
        (512, V::STRING | V::NULL, 6),
        (512, V::BOOL | V::UNDEFINED, 4),
        (512, V::OBJECT | V::ARRAY | V::NULL, 5),
        (512, V::NUMBER, 1),
        (512, V::NULL, 3),
        (512, V::CELL, 7),
    ] {
        input.graph.locals =
            definitions(&input, &ibc, &format!("{head}{key} {total} {mask}")).unwrap();
        let request = input.encode(&ibc);
        let mut response = worker(&request, true);
        let check = |bytes: &[u8]| validate(&p, &input, &request, bytes);
        let stats = check(&response).unwrap();
        assert_eq!(stats.graph.producers, usize::from(storage != 0));
        assert_eq!(stats.graph.checks.contracts, 0);
        let nodes = HEADER + 4 * (input.functions + PLAN * input.ops.len());
        let slots = nodes + 40 * input.ops.len();
        let word = |at| u32::from_le_bytes(response[at..at + 4].try_into().unwrap());
        let id = word(nodes + 40 * i + 4) as usize;
        let at = slots + 4 * BINDING * id;
        let result = slots + 4 * BINDING * (owner + 1);
        assert_eq!(word(at + 12), if storage == 0 { 0 } else { mask.into() });
        assert_eq!(word(at + 16), storage);
        assert_eq!(word(result + 12), 0);
        assert_eq!(word(result + 16), storage);
        for pos in [at + 8, at + 12, at + 16, result + 12, result + 16] {
            response[pos] ^= 1;
            assert!(check(&response).is_err());
            response[pos] ^= 1;
        }
    }
}
