use super::*;
use crate::program::Locations;
use ibex_compile::{CompileOptions, compile_source};

const SCORE: &str = r#"
function score(row, visit, save) {
  const before = { x: row.x };
  row.visits += 1;
  const weight = visit(row);
  if (weight === null) return save(before, before);
  return before.x * weight + row.y;
}
function reduce(rows, visit, save) {
  let total = 0;
  for (let i = 0; i < rows.length; i++) total += score(rows[i], visit, save);
  return total;
}
reduce([], () => 3, (a,b) => a === b);
"#;

fn graph() -> Program {
    let bytes = compile_source(
        SCORE,
        &CompileOptions {
            filename: "score.js".into(),
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap();
    Program::analyze(&ibex_bc::verify_module_header(&bytes).unwrap(), None).unwrap()
}

fn example(program: &Program) -> (Flow<'_>, Flow<'_>) {
    let id = |loops| {
        program
            .bodies
            .iter()
            .find(|b| b.meta.num_params == 3 && b.has_loops == loops)
            .unwrap()
            .fn_id
    };
    (
        Flow::new(program, id(true)).unwrap(),
        Flow::new(program, id(false)).unwrap(),
    )
}

#[test]
fn verify_ssa_and_reject_missing_or_reordered_values() {
    let program = graph();
    for id in 0..program.bodies.len() as u32 {
        let flow = Flow::new(&program, id).unwrap();
        assert!(flow.verify(), "fn#{id}");
    }
    let (mut outer, mut inner) = example(&program);
    let back = outer
        .blocks
        .iter_mut()
        .flat_map(|b| b.successors.iter_mut())
        .find(|e| e.charge)
        .unwrap();
    back.arguments.pop().unwrap();
    assert!(!outer.verify());
    let invoke = program.functions[inner.body.fn_id as usize].calls[0].index;
    let before = inner.step(invoke).before;
    let after = inner.step(invoke).after;
    for loc in [
        Locations::FIELDS,
        Locations::PROTOTYPES,
        Locations::CAPTURES,
        Locations::BUFFERS,
        Locations::INDEXED,
    ] {
        assert!(!before.unchanged(&after, loc));
    }
    inner.steps[invoke].after = before;
    assert!(!inner.verify());
}

#[test]
fn callback_recovery_preserves_store_roots_and_aliases() {
    let program = graph();
    let (outer, inner) = example(&program);
    let edges = |id: u32| &program.functions[id as usize].calls;
    let call = edges(outer.body.fn_id)[0].index;
    let parent = outer
        .frame(Checkpoint {
            index: call,
            phase: Phase::Pending,
        })
        .unwrap();
    let visit = &edges(inner.body.fn_id)[0];
    let save = &edges(inner.body.fn_id)[1];
    let pending = Checkpoint {
        index: visit.index,
        phase: Phase::Pending,
    };
    let returned = Checkpoint {
        phase: Phase::Returned,
        ..pending
    };
    let child = inner.frame(pending).unwrap();
    let after = inner.frame(returned).unwrap();
    let store = inner
        .body
        .insts
        .iter()
        .take(visit.index)
        .rfind(|inst| matches!(inst.op, DecodedOp::PutById { .. }))
        .unwrap();
    assert_eq!(child.committed.order, Origin::Operation(store.pc));
    assert_eq!(after.committed.order, Origin::Operation(child.pc));
    assert_eq!(after.resume, child.pc + inner.body.insts[visit.index].len);
    assert_eq!(save.site.args[0], save.site.args[1]);
    let temporary = save.site.args[0];
    assert!(child.roots.contains(temporary) && after.roots.contains(temporary));
    assert!(after.roots.contains(visit.site.dst));
    let valid =
        |map: &FrameState| outer.check_child(call, &parent, inner.body.fn_id, &inner, pending, map);
    assert!(valid(&child));
    assert!(!valid(&after));
    let mut invalid = child.clone();
    invalid.roots.remove(temporary);
    assert!(!valid(&invalid));
    let mut invalid = child.clone();
    invalid.resume += 1;
    assert!(!valid(&invalid));
    let mut invalid = child.clone();
    invalid.committed = after.committed;
    assert!(!valid(&invalid));
    let mut invalid = child.clone();
    invalid.checkpoint.phase = Phase::Returned;
    assert!(!valid(&invalid));
    let mut invalid = child.clone();
    invalid.slots.pop();
    assert!(!valid(&invalid));
    let mut invalid = child.clone();
    invalid.digest ^= 1;
    assert!(!valid(&invalid));
}

#[test]
fn private_field_survives_only_while_unreachable() {
    let programs = [
        ("visit(row)", 1),
        ("if (row.ok) visit(row)", 1),
        ("if (row.ok) visit(saved)", 0),
        ("visit(row, saved)", 0),
        ("row.x = saved; visit(row)", 0),
        ("saved.x = row.y", 0),
        ("visit(saved); saved = row", 0),
    ];
    for (middle, n) in programs {
        let source = format!(
            "function sample(row, visit) {{ let saved = {{ x: row.x }}; {middle};
                if (row.no) return visit(saved);
                return saved.x; }}
             sample({{x: 2}}, () => 1)"
        );
        let bytes = compile_source(
            &source,
            &CompileOptions {
                filename: "fields.js".into(),
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let program = Program::analyze(&view, None).unwrap();
        let body = program
            .bodies
            .iter()
            .find(|b| b.meta.num_params == 2)
            .unwrap();
        let flow = Flow::new(&program, body.fn_id).unwrap();
        assert!(flow.verify());
        let fields = flow.private_fields(&view);
        assert_eq!(fields.len(), n, "{middle}: {fields:?}");
        for field in fields {
            assert!(field.allocation < field.store && field.store < field.read);
            assert_eq!(field.slot, 0);
        }
    }
}
