//! Verify the region planner shared with the C11 lowering.
pub(super) use ibex_aot::linked::find;
#[cfg(test)]
use ibex_vm::abi::AotEditRow;

#[test]
fn virtual_iterator_result_must_be_dead_on_exhaustion() {
    use ibex_bc::Opcode;
    use ibex_bc::decode::{DecodedOp::IterNext, decode_all};

    let mut bytes = super::tests::script(include_str!(
        "../../../ibex-vm/src/modules_rt/edit_rows/prefix/walk.js"
    ));
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let (_, row) = (0..view.header.num_functions)
        .find_map(|id| find(&view, id))
        .unwrap();
    assert!(row.is_map_prefix());
    let code = view
        .function_code(&view.function_meta(row.fn_id).unwrap())
        .unwrap();
    let (target, value) = decode_all(code)
        .unwrap()
        .iter()
        .find_map(|inst| match inst.op {
            IterNext { target, dst, .. } => Some((target, dst)),
            _ => None,
        })
        .unwrap();

    // Expose the previous result via the next iteration's exhausted edge.
    // This leaves the prefix comparison and its normal continuation intact.
    assert_eq!(code[target], Opcode::LoadNull as u8);
    let at = code.as_ptr().addr() - bytes.as_ptr().addr() + target;
    bytes[at..at + 2].copy_from_slice(&[Opcode::Ret as u8, value]);
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    assert!(AotEditRow::map_prefix_candidate(&view, row.fn_id).is_some());
    assert!(find(&view, row.fn_id).is_none());
}

// @ref LLP 0037.000#94 — exposing a skipped temporary retains the inner row only.
#[test]
fn band_requires_dead_setup_temporaries() {
    let source = include_str!("../../../ibex-vm/src/modules_rt/edit_rows/band/walk.js");
    for (stmt, kind) in [
        ("return best;", "byte_edit_distance_band"),
        ("return begin;", "byte_edit_distance_row"),
        ("return letter;", "byte_edit_distance_row"),
    ] {
        let bytes = super::tests::script(&source.replace("return best;", stmt));
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let (found, _) = (0..view.header.num_functions)
            .find_map(|id| find(&view, id))
            .unwrap();
        assert_eq!(found, kind, "{stmt}");
    }
}

// @ref LLP 0037.000#96 — decline the wider path when the step is observable.
#[test]
fn scan_requires_the_uninterrupted_iterator_path() {
    let source = include_str!("../../../ibex-vm/src/modules_rt/edit_rows/band/scan.js");
    for (stmt, kind) in [
        ("continue outer;", "byte_edit_distance_scan"),
        (
            "{ visit(key, row); continue outer; }",
            "byte_edit_distance_band",
        ),
    ] {
        let bytes = super::tests::script(&source.replace("continue outer;", stmt));
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let (found, _) = (0..view.header.num_functions)
            .find_map(|id| find(&view, id))
            .unwrap();
        assert_eq!(found, kind, "{stmt}");
    }
}
