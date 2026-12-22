use super::*;
use crate::analyze::op_use_def;
#[derive(Default)]
pub(super) struct Routes {
    receiver: Option<u8>,
    fields: BTreeMap<u16, u8>,
}
impl Routes {
    pub(super) fn emit(out: &mut String, f: &FuncAnalysis) -> Self {
        let Some(LoadThis(this)) = f.insts.first().map(|i| i.op) else {
            return Self::default();
        };
        // Receiver identity is stable throughout this activation. All successful
        // writes are to existing SMI slots, leaving every field offset valid.
        if f.insts[1..]
            .iter()
            .any(|i| op_use_def(i.op, f.meta.num_regs).1.contains(this))
        {
            return Self::default();
        }
        let mut keys = BTreeMap::<u16, (u8, usize)>::new();
        for i in &f.insts {
            if let GetById { ic, obj, atom, .. } = i.op
                && obj == this
            {
                keys.entry(atom).or_insert((ic, 0)).1 += 1;
            }
        }
        let fields = keys
            .into_iter()
            .filter(|(_, (_, n))| *n > 1)
            .map(|(atom, (ic, _))| (atom, ic))
            .collect::<BTreeMap<_, _>>();
        if fields.is_empty() {
            return Self::default();
        }
        writeln!(
            out,
            r#"    if ((self&PTAG_MASK)!=PTAG_OBJECT) return 0;
    uint8_t *receiver=cage+(uint32_t)self;
    uint32_t receiver_shape=rd_u32(receiver+OFF_HDR_EXTRA),capacity=rd_u32(receiver)>>16;
    if (*receiver!=CELL_OBJECT || !receiver_shape) return 0;"#
        )
        .unwrap();
        for (&atom, &ic) in &fields {
            writeln!(out,r#"    const uint8_t *data_{atom}=tx_slot(cage,receiver,receiver_shape,capacity,ic[{ic}].entries);
    if(!data_{atom}) return 0;"#).unwrap();
        }
        Self {
            receiver: Some(this),
            fields,
        }
    }

    pub(super) fn read(&self, i: &crate::analyze::Inst) -> Option<String> {
        if let GetById { dst, obj, atom, .. } = i.op
            && Some(obj) == self.receiver
            && self.fields.contains_key(&atom)
        {
            return Some(format!("v{dst}=unpack_sv(cage,rd_u32(data_{atom}));"));
        }
        None
    }
}
