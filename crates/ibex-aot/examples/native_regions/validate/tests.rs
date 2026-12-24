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
    let input = Input::from_program(&p).unwrap();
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

fn worker(request: &[u8], ok: bool) -> Vec<u8> {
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
        let row = |i| 48 + 4 * (input.functions + PLAN * i);
        let saved = row(call) + 32 + dst / 8;
        let mask = 1 << (dst % 8);
        assert_ne!(bytes[saved] & mask, 0);
        bytes[saved] ^= mask;
        assert!(check(&bytes).is_err());
        bytes[saved] ^= mask;
        // Version, digest, effect summary, sentinel, phase, successor,
        // write set, load source and crossing flags must all agree.
        for index in [
            0,
            16,
            52,
            row(0),
            row(call) + 64,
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
        bad[48 + 4 * 31..48 + 4 * 32].fill(255);
        worker(&bad, false);
    }
}
