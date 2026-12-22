//! @ref LLP 0037.000.000#4 — cache only a private number across effects.
//! Keep the actual object rooted and perform every allocation and store.
use super::*;

#[derive(Default)]
pub(super) struct Scalars {
    stores: BTreeMap<usize, u32>,
    reads: BTreeMap<usize, (u32, u8)>,
}

impl Scalars {
    pub fn assign(mode: Mode, view: &ModuleView<'_>, flow: &Flow<'_>, first: u32) -> Self {
        let mut plan = Self::default();
        if matches!(mode, Mode::Scalar | Mode::Verify) {
            for field in flow.private_fields(view) {
                let next = first + plan.stores.len() as u32;
                if next < first + 3 || plan.stores.contains_key(&field.store) {
                    let d = *plan.stores.entry(field.store).or_insert(next);
                    plan.reads.insert(field.read, (d, field.slot));
                }
            }
        }
        plan
    }

    pub fn count(&self) -> usize {
        self.reads.len()
    }

    pub fn save(&self, a: &mut Arm64Asm<'_>) {
        for &d in self.stores.values() {
            a.str_d(d, X_SP, 96 + (d - 8) * 8);
        }
    }

    pub fn restore(&self, a: &mut Arm64Asm<'_>) {
        for &d in self.stores.values() {
            a.ldr_d(d, X_SP, 96 + (d - 8) * 8);
        }
    }
}

impl Lower<'_> {
    pub(super) fn remember(&mut self, i: usize, value: u8) {
        if let Some(&d) = self.scalars.stores.get(&i) {
            // No unrooted pointer in the private bank, even on a branch
            // where the old field will never be used.
            self.load(9, value);
            self.a.mov_imm64(10, VAL_FIRST_TAG_BITS);
            self.a.cmp_x(9, 10);
            self.a.csel_x(9, 9, 10, ArmCond::Cc);
            self.a.fmov_d_x(d, 9);
        }
    }

    pub(super) fn forwarded(&mut self, i: usize, obj: u8, miss: Label) -> bool {
        let Some(&(d, slot)) = self.scalars.reads.get(&i) else {
            return false;
        };
        self.a.fmov_x_d(9, d);
        self.a.mov_imm64(10, VAL_FIRST_TAG_BITS);
        self.a.cmp_x(9, 10);
        self.a.b_cond(ArmCond::Cs, miss);
        if self.mode == Mode::Verify {
            // Re-read the object through its GC-updated slot after any
            // callback. Compare bits, including the sign of zero.
            self.load(9, obj);
            self.a.add_x_uxtw(9, X_CAGE, 9);
            self.a
                .ldr_w(9, 9, OBJ_OFF_SLOTS as u32 + 4 * u32::from(slot));
            self.a.unpack_sv(None);
            self.a.fmov_x_d(10, d);
            self.a.cmp_x(9, 10);
            let ok = self.a.buf.new_label();
            self.a.b_cond(ArmCond::Eq, ok);
            self.a.buf.emit_u32(0xd420_0000); // brk #0
            self.a.buf.bind(ok);
        }
        true
    }
}
