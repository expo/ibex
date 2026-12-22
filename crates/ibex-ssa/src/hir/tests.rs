use super::*;

#[test]
fn shared_caches_decline_inline_pairs() {
    use ibex_bc::{Opcode, decode::decode_all};
    let mut snap = crate::snapshot::FeedbackSnapshot { live_realm: true, ..Default::default() };
    snap.inline_pairs.push((1, [(24, 0), (42, 1)]));
    snap.ic_hints.insert(0, crate::snapshot::IcHint::PolyOwnInline {
        slots: InlineSlots([(24, 0), (42, 1), (0, 0), (0, 0)]),
    });
    snap.ic_hints.insert(1, crate::snapshot::IcHint::StringSlice { proto_mutation_epoch: 17 });
    for first in [0, 1] {
        let code = [Opcode::GetById8 as u8, 2, 0, 1, first, Opcode::PutById8 as u8, 1, 2, 2, 1];
        let mut hir = HirFunction::new(0, 3, 2);
        let (track, slice) = hir.record_inline_hints(&snap, &decode_all(&code).unwrap(), &code, true);
        assert_eq!(slice, first != 1);
        assert_eq!(track, first != 1 && std::env::var_os("IBEX_JIT_NO_POLY_LOAD_GVN").is_none());
        assert_eq!(hir.inline_pairs.is_empty(), first == 1);
    }
}
