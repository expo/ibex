use super::*;
use crate::validate::tests::{observed_invocation, worker};

#[test]
fn reject_a_feasible_flow_needing_a_reverse_edge() {
    // Undo 2 -> 4 and route 2 -> 5, 3 -> 4. A search that only
    // follows original edges accepts the first, nonmaximal flow.
    let net = Network {
        vertices: 6,
        edges: vec![
            (0, 2, 1),
            (0, 3, 1),
            (2, 4, 1),
            (2, 5, 1),
            (3, 4, 1),
            (4, 1, 1),
            (5, 1, 1),
        ],
    };
    let request = net.encode(b"module").unwrap();
    let reply = |flow: [u64; 7]| {
        let mut bytes = request[..HEADER].to_vec();
        bytes.extend(flow.into_iter().flat_map(u64::to_le_bytes));
        bytes
    };
    let best = reply([1, 1, 0, 1, 1, 1, 1]);
    assert_eq!(
        net.verify(&request, &best).unwrap(),
        [true, false, false, false, false, false]
    );
    for bad in [
        reply([1, 0, 1, 0, 0, 1, 0]),
        reply([1, 1, 0, 0, 1, 1, 1]),
        reply([1, 2, 0, 1, 2, 2, 1]),
        best[..best.len() - 1].to_vec(),
        [&best[..], &[0]].concat(),
    ] {
        assert!(net.verify(&request, &bad).is_err());
    }
    assert!(net.verify(&net.encode(b"foreign").unwrap(), &best).is_err());
}

#[test]
#[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
fn select_shared_prerequisites_and_break_ties_without_guards() {
    for cost in [5, 8, 9] {
        // Neither four-unit benefit pays the bill alone. The prerequisite
        // cycle must stay together. A tied selection buys neither proof.
        let net = Network {
            vertices: 6,
            edges: vec![
                (0, 2, 4),
                (0, 3, 4),
                (2, 4, 9),
                (3, 5, 9),
                (4, 5, 9),
                (5, 4, 9),
                (4, 1, cost),
            ],
        };
        let req = net.encode(b"cycle").unwrap();
        let chosen = net.verify(&req, &worker(&req, true)).unwrap();
        assert_eq!(chosen[2..], [cost < 8; 4]);
        let mut bad = req.clone();
        bad[HEADER..HEADER + 4].copy_from_slice(&6u32.to_le_bytes());
        worker(&bad, false);
    }
}

#[test]
#[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
fn price_the_saved_caller_before_overwriting_the_result() {
    let (ibc, p, mut input, magic, edge) =
        observed_invocation("return x", "const a = x.v; f(x); return a;");
    let (i, op) = input
        .ops
        .iter()
        .enumerate()
        .find(|(_, op)| op.reads != 0)
        .unwrap();
    let obs = [i as u32, u32::from(op.dst), 512, 1024];
    for count in [255, 256, 257] {
        let mut sites = vec![0; input.ops.len()];
        let rows = format!("{magic}\n{edge} {count} ? ?");
        input.graph.votes =
            crate::profile::read(&p, &input, &ibc, &rows, |i, n| sites[i] += u64::from(n)).unwrap();
        let proposal = |src: &Input| {
            let req = src.encode(&ibc);
            validate::checked(&p, src, &req, &worker(&req, true))
                .unwrap()
                .1
        };
        input.graph.locals.clear();
        let base = proposal(&input);
        input.graph.locals.push(obs);
        let full = proposal(&input);
        let bid = Bid::build(&input, &sites, &base, &full).unwrap();
        let req = bid.network.encode(&ibc).unwrap();
        let choice = bid.network.verify(&req, &worker(&req, true)).unwrap();
        let bytes = bid.observations(&choice, &input, &ibc).unwrap();
        let kept = crate::profile::definitions(&input, &ibc, std::str::from_utf8(&bytes).unwrap())
            .unwrap();
        assert_eq!(kept.len(), usize::from(count > 256));
        input.graph.locals = kept;
        assert_eq!(proposal(&input), if count > 256 { full } else { base });
    }
}

// @ref LLP 0037.000.001#19-price-operations-with-all-their-operands — two checks must earn back their joint cost.
#[test]
#[ignore = "requires the compiled Laser S worker in IBEX_LASER_PLANNER"]
fn price_complete_local_uses_and_verify_again() {
    use ibex_compile::{CompileOptions, compile_source};

    for (expr, count, expected) in [
        ("a+b + (a-b)", 2, 0),
        ("a+b + (a-b) + a*b", 1, 0),
        ("a+b + (a-b) + a*b", 2, 2),
    ] {
        let ibc = compile_source(
            &format!("function pair(o) {{ const a=o.x,b=o.y; return {expr}; }} pair({{x:1,y:2}});"),
            &CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let header = ibex_bc::verify_module_header(&ibc).unwrap();
        let program = Program::analyze(&header, None).unwrap();
        let mut input = Input::from_program(&program, None).unwrap();
        let observations = input
            .ops
            .iter()
            .enumerate()
            .filter(|(_, op)| op.reads != 0)
            .map(|(i, op)| [i as u32, u32::from(op.dst), 512, 3])
            .collect::<Vec<_>>();
        assert_eq!(observations.len(), 2);
        let solve = |x: &Input| {
            let req = x.encode(&ibc);
            let answer = worker(&req, true);
            let (_, words) = validate::checked(&program, x, &req, &answer).unwrap();
            // No call contracts are present in this fixture.
            let producers = Tables::new(x, &words)
                .slots
                .iter()
                .filter(|slot| slot[3] != 0)
                .count();
            (producers, words)
        };
        input.graph.locals.extend_from_slice(&observations[..count]);
        assert_eq!(solve(&input).0, 0);
        let old = worker(&input.encode(&ibc), true);
        input.demand = true;
        assert!(validate::checked(&program, &input, &input.encode(&ibc), &old).is_err());
        let (producers, full) = solve(&input);
        assert_eq!(producers, count);
        let rows = std::mem::take(&mut input.graph.locals);
        let (_, base) = solve(&input);
        input.graph.locals = rows;
        let sites = vec![0; input.ops.len()];
        let bid = Bid::build(&input, &sites, &base, &full).unwrap();
        let req = bid.network.encode(&ibc).unwrap();
        let selected = bid.network.verify(&req, &worker(&req, true)).unwrap();
        let bytes = bid.observations(&selected, &input, &ibc).unwrap();
        input.graph.locals =
            crate::profile::definitions(&input, &ibc, std::str::from_utf8(&bytes).unwrap())
                .unwrap();
        assert_eq!(input.graph.locals.len(), expected);
        assert_eq!(solve(&input).0, expected);
    }
}
