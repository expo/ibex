//! @ref LLP 0004#byte-edit-distance-rows — bind only after exact app unit admission.

mod band;
mod prefix;

use crate::abi::AotEditRow;
use crate::vm::Vm;
use ibex_bc::Opcode;
use ibex_bc::decode::{DecodedOp, decode_all, decode_inst};
use ibex_bc::format::ModuleView;
use std::sync::Arc;

impl AotEditRow {
    fn field_target(&self) -> u32 {
        u32::from_le_bytes([self.column, self.limit, self.minimum, self.matrix])
    }

    /// @ref LLP 0037.000#29 — share one bytecode proof between selection and
    /// binding. The dispatcher still checks the current closure and both PICs.
    pub fn valid_field_run(&self, view: &ModuleView<'_>) -> bool {
        let target = self.field_target();
        if !self.is_field_run() || self.query != 0 || self.letter != 0 || target == self.fn_id {
            return false;
        }
        let Some(caller) = view.function_meta(self.fn_id) else {
            return false;
        };
        let Some(child) = view.function_meta(target) else {
            return false;
        };
        if caller.exc_count != 0
            || child.flags != 0
            || child.exc_count != 0
            || child.num_upvalues != 0
            || child.num_params != 2
            || !(2..=32).contains(&child.num_regs)
            || child.code_len > 24
            || self.global_ic == self.method_ic
            || u16::from(self.global_ic.max(self.method_ic)) >= child.num_ics
        {
            return false;
        }
        let Some(code) = view.function_code(&caller) else {
            return false;
        };
        let Some(leaf) = view.function_code(&child) else {
            return false;
        };
        self.matches_header(code, caller.num_regs) && self.matches_leaf(leaf, child.num_regs)
    }

    fn matches_header(&self, code: &[u8], regs: u16) -> bool {
        // The linked PC must land on an instruction boundary. Avoid allocating
        // a decoded copy of the entire enclosing function for three operations.
        let pc = self.pc as usize;
        let mut at = 0;
        while at < pc {
            let Ok(i) = decode_inst(code, at) else {
                return false;
            };
            at += i.len;
        }
        if at != pc {
            return false;
        }
        let Ok(call) = decode_inst(code, at) else {
            return false;
        };
        let DecodedOp::Call2 {
            dst,
            callee,
            a0,
            a1,
        } = call.op
        else {
            return false;
        };
        let Ok(add) = decode_inst(code, at + call.len) else {
            return false;
        };
        let Ok(edge) = decode_inst(code, add.pc + add.len) else {
            return false;
        };
        let sum = self.previous;
        let limit = self.current;
        // The next Call2 kills dst. Nothing else written in the chunk
        // may clobber a value that the next iteration will read.
        let live = [dst, callee, a0, a1, sum, limit];
        live.iter()
            .enumerate()
            .all(|(i, &r)| u16::from(r) < regs && !live[..i].contains(&r))
            && add.op
                == (DecodedOp::Add {
                    dst: sum,
                    a: sum,
                    b: dst,
                })
            && edge.op
                == (DecodedOp::IncAndJLessN {
                    ra: a1,
                    rb: limit,
                    target: pc,
                })
    }

    fn matches_leaf(&self, code: &[u8], regs: u16) -> bool {
        use DecodedOp::{Add, GetById, Ret};
        let Ok(body) = decode_all(code) else {
            return false;
        };
        let [first, second, combine, finish, ret] = body.as_slice() else {
            return false;
        };
        let GetById {
            dst: x,
            obj: 0,
            ic: first_ic,
            ..
        } = first.op
        else {
            return false;
        };
        let GetById {
            dst: y,
            obj: 0,
            ic: second_ic,
            ..
        } = second.op
        else {
            return false;
        };
        let Add { dst: tmp, a, b } = combine.op else {
            return false;
        };
        let Add { dst, a: left, b: 1 } = finish.op else {
            return false;
        };
        // Neither read can overwrite the second parameter. The first sum
        // may reuse the receiver because both reads are already complete.
        first_ic == self.global_ic
            && second_ic == self.method_ic
            && x > 1
            && y > 1
            && x != y
            && tmp != 1
            && [x, y, tmp, dst].iter().all(|&r| u16::from(r) < regs)
            && (a, b, left) == (x, y, tmp)
            && ret.op == Ret(dst)
    }
}

impl Vm {
    /// The trusted compiler proves the loop and liveness against these exact bytes.
    /// Check all addressing here before publishing the per-module table to C.
    pub(crate) fn bind_edit_rows(&mut self, rows: &[AotEditRow]) -> Result<(), String> {
        let module = self.current_module().ok_or("no active module")?;
        let view = module.view();
        let nf = module.funcs.len();
        if rows.len() > nf {
            return Err("too many edit rows".into());
        }
        let mut dense = match rows.first() {
            Some(&first) => vec![
                AotEditRow {
                    pc: u32::MAX,
                    ..first
                };
                nf
            ],
            None => Vec::new(),
        };
        for &r in rows {
            let id = r.fn_id as usize;
            let meta = module
                .func_metas
                .get(id)
                .ok_or("invalid edit row function")?;
            if dense[id].pc != u32::MAX {
                return Err(format!("duplicate edit row for fn#{id}"));
            }
            if r.is_map_prefix() {
                // @ref LLP 0037.000#117 — an older artifact still authorizes
                // only one edge, even on a newly recognized longer path.
                let actual = AotEditRow::map_prefix_candidate(&view, r.fn_id).map(|(mut row, _)| {
                    if !r.is_map_chain() { row.reserved[1] = 2; }
                    row
                });
                if actual != Some(r) {
                    return Err(format!("invalid map prefix for fn#{id}"));
                }
                dense[id] = r;
                continue;
            }
            if r.is_field_run() {
                if !r.valid_field_run(&view) {
                    return Err(format!("invalid field run for fn#{id}"));
                }
                dense[id] = r;
                continue;
            }
            let code = view.function_code(meta).ok_or("invalid edit row code")?;
            let mut inner = r;
            if r.is_edit_band() {
                inner.pc = r.pc.checked_add(u32::from(r.reserved[0])).ok_or("invalid edit band PC")?;
                inner.reserved = [0; 2];
                // @ref LLP 0037.000#96 — accept an older one-row descriptor
                // even when today's compiler could continue into the next key.
                let found = inner.edit_band(&view).map(|(mut row, _)| {
                    if !r.is_edit_scan() { row.reserved[1] = 3; }
                    row
                });
                if found != Some(r) {
                    return Err(format!("invalid edit band for fn#{id}"));
                }
            }
            let head = code.get(inner.pc as usize..).unwrap_or_default();
            let inputs = [r.limit, r.matrix, r.previous, r.current, r.query, r.letter];
            if !matches!(
                head.first().copied().and_then(Opcode::from_u8),
                Some(Opcode::JLess | Opcode::JLessN | Opcode::JLess8 | Opcode::JLessN8)
            ) || head.get(1..3) != Some([r.column, r.limit].as_slice())
                || inner.reserved != [0; 2]
                || r.column == r.minimum
                || inputs.contains(&r.column)
                || inputs.contains(&r.minimum)
                || inputs
                    .into_iter()
                    .chain([r.column, r.minimum])
                    .any(|reg| u16::from(reg) >= meta.num_regs)
                || u16::from(r.global_ic.max(r.method_ic)) >= meta.num_ics
                || r.global_ic == r.method_ic
            {
                return Err(format!("invalid edit row for fn#{id}"));
            }
            dense[id] = r;
        }
        for row in rows {
            self.ensure_verified(row.fn_id).map_err(|e| e.to_string())?;
            if row.is_field_run() {
                self.ensure_verified(row.field_target())
                    .map_err(|e| e.to_string())?;
            }
        }
        self.current_module_mut().unwrap().edit_rows =
            (!dense.is_empty()).then(|| Arc::from(dense));
        self.activate_module(self.active_module);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RunOutcome, VerifiedModule, VmConfig};

    #[test]
    fn field_run_requires_exact_caller_leaf_and_caches_before_publication() {
        use ibex_bc::{Emitter, FuncBuild, ModuleBuilder};
        let mut builder = ModuleBuilder::new();
        let x = builder.intern_string("x");
        let y = builder.intern_string("y");
        let mut caller = Emitter::new();
        caller.emit_u8(Opcode::LoadZero, 3);
        caller.emit_u8(Opcode::LoadZero, 4);
        caller.emit_raw(&[Opcode::Call2 as u8, 5, 0, 1, 4]);
        caller.emit_u8_u8_u8(Opcode::Add, 3, 3, 5);
        caller.emit_u8_u8_i8(Opcode::IncAndJLessN8, 4, 2, -9);
        caller.emit_u8(Opcode::Ret, 3);
        let caller = caller.finish();
        let mut leaf = Emitter::new();
        leaf.emit_raw(&[Opcode::GetById8 as u8, 2, 0, x as u8, 0]);
        leaf.emit_raw(&[Opcode::GetById8 as u8, 3, 0, y as u8, 1]);
        leaf.emit_u8_u8_u8(Opcode::Add, 2, 2, 3);
        leaf.emit_u8_u8_u8(Opcode::Add, 2, 2, 1);
        leaf.emit_u8(Opcode::Ret, 2);
        let leaf = leaf.finish();
        let row = AotEditRow::field_run(0, 4, 1, 3, 2, 0, 1);
        // Reject an overwritten callee, a mismatched increment and a wrong backedge.
        for (offset, value) in [(6, 5), (14, 3), (16, 0)] {
            let mut wrong = caller.clone();
            wrong[offset] = value;
            assert!(!row.matches_header(&wrong, 6));
        }
        // Clobber the receiver or index, read a different base, or return the wrong sum.
        for (offset, value) in [(1, 0), (6, 1), (7, 2), (10, Opcode::Sub as u8), (19, 3)] {
            let mut wrong = leaf.clone();
            wrong[offset] = value;
            assert!(!row.matches_leaf(&wrong, 4));
        }
        for (name_str, num_regs, num_params, num_ics, code) in
            [(x, 6, 3, 0, caller), (y, 4, 2, 2, leaf)]
        {
            builder.add_function(FuncBuild {
                name_str,
                num_regs,
                num_params,
                num_ics,
                num_upvalues: 0,
                flags: 0,
                code,
                handlers: vec![],
            });
        }
        builder.set_entry(0);
        let bytes = builder.finish();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        assert!(row.valid_field_run(&view));
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        vm.load_module(bytes.clone()).unwrap();
        vm.bind_edit_rows(&[row]).unwrap();
        let live = vm.state.aot_edit_rows;
        assert!(!live.is_null());
        assert!(vm.bind_edit_rows(&[row, row]).is_err());
        for bad in [
            AotEditRow {
                reserved: [0, 2],
                ..row
            },
            AotEditRow { matrix: 1, ..row },
            AotEditRow { query: 1, ..row },
            AotEditRow { pc: 5, ..row },
            AotEditRow { previous: 4, ..row },
            AotEditRow { current: 3, ..row },
            AotEditRow {
                global_ic: 1,
                method_ic: 0,
                ..row
            },
            AotEditRow {
                method_ic: 2,
                ..row
            },
        ] {
            assert!(!bad.valid_field_run(&view));
            assert!(vm.bind_edit_rows(&[bad]).is_err());
            assert_eq!(vm.state.aot_edit_rows, live);
        }
    }

    fn fixture() -> (Vec<u8>, AotEditRow) {
        let source = include_str!("../../../ibex-aot/tests/fixtures/edit_distance_row.js").replace(
            "console.log(results.join",
            "globalThis.answer = (results.join",
        );
        let bytes = ibex_compile::compile_source(&source, &Default::default()).unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let (fn_id, plan) = (0..view.header.num_functions)
            .find_map(|id| ibex_bc::edit_distance::find(&view, id).map(|p| (id, p)))
            .unwrap();
        let row = AotEditRow {
            fn_id,
            pc: plan.pc,
            column: plan.column,
            limit: plan.limit,
            minimum: plan.minimum,
            matrix: plan.matrix,
            previous: plan.previous,
            current: plan.current,
            query: plan.query,
            letter: plan.letter,
            global_ic: plan.global_ic,
            method_ic: plan.method_ic,
            reserved: [0; 2],
        };
        (bytes, row)
    }

    #[test]
    fn edit_rows_follow_exact_modules_and_template_reset() {
        let (bytes, row) = fixture();
        let module = VerifiedModule::from_bytes(bytes).unwrap();
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let empty = vm.capture_realm_template().unwrap();
        vm.load_verified_module(&module).unwrap();
        vm.bind_edit_rows(&[row]).unwrap();
        let table = vm.state.aot_edit_rows;
        assert!(!table.is_null());
        assert!(vm.bind_edit_rows(&[row, row]).is_err());
        for bad in [
            AotEditRow {
                fn_id: u32::MAX,
                ..row
            },
            AotEditRow {
                pc: u32::MAX,
                ..row
            },
            AotEditRow {
                minimum: row.column,
                ..row
            },
            AotEditRow {
                matrix: u8::MAX,
                ..row
            },
            AotEditRow {
                method_ic: u8::MAX,
                ..row
            },
            AotEditRow {
                reserved: [1, 0],
                ..row
            },
        ] {
            assert!(vm.bind_edit_rows(&[bad]).is_err());
            assert_eq!(vm.state.aot_edit_rows, table);
        }
        let warm = vm.capture_realm_template().unwrap();
        vm.load_verified_module(&module).unwrap();
        assert!(vm.state.aot_edit_rows.is_null());
        vm.activate_module(0);
        assert_eq!(vm.state.aot_edit_rows, table);
        vm.reset_from_template(&empty).unwrap();
        assert!(vm.state.aot_edit_rows.is_null());
        vm.reset_from_template(&warm).unwrap();
        assert_eq!(vm.state.aot_edit_rows, table);
        vm.bind_edit_rows(&[]).unwrap();
        assert!(vm.state.aot_edit_rows.is_null());
        vm.reset_from_template(&warm).unwrap();
        assert_eq!(vm.state.aot_edit_rows, table);
    }

    #[test]
    fn edit_row_without_native_entry_preserves_stores_getters_throws_and_pauses() {
        let (bytes, row) = fixture();
        let run = |step, enable, stress| {
            let mut vm = Vm::new(VmConfig {
                fuel_budget: step,
                lockdown: false,
                ..VmConfig::default()
            })
            .unwrap();
            vm.load_module(bytes.clone()).unwrap();
            if enable {
                vm.bind_edit_rows(&[row]).unwrap();
                let func = &vm.current_module().unwrap().funcs[row.fn_id as usize];
                assert!(func.aot_fn.is_none() && !func.code.is_null() && !func.ics.is_null());
            }
            vm.heap.gc_stress = stress;
            vm.state.gc_stress = u32::from(stress);
            let mut result = vm.run_loaded_module_stepped().unwrap();
            let mut pauses = Vec::new();
            while matches!(result, RunOutcome::OutOfFuel) {
                pauses.push(vm.fuel_spent());
                assert!(pauses.len() < 1000);
                result = vm.resume_with_fuel(step).unwrap();
            }
            let answer = vm.get_global("answer");
            let output = vm.format_value(answer);
            assert_eq!(
                output,
                "1/0/3|1/0/2|0/1/1|NaN/1/2|2/2/2|-1/1/undefined|0/0/0|3/3/3|1|stop|3|1|21|0"
            );
            #[cfg(feature = "aot-census")]
            {
                let mut log = Vec::new();
                vm.write_aot_census(&mut log).unwrap();
                let log = String::from_utf8(log).unwrap();
                let expect_work = enable && !stress && step > 1;
                assert_eq!(!log.contains("\"edit_row_chunks\":0"), expect_work, "{log}");
                assert_eq!(
                    !log.contains("\"edit_row_columns\":0"),
                    expect_work,
                    "{log}"
                );
            }
            (vm.fuel_spent(), pauses)
        };
        for step in [1, 7, u64::MAX] {
            assert_eq!(run(step, false, false), run(step, true, false));
        }
        assert_eq!(run(u64::MAX, false, false), run(u64::MAX, true, true));
    }
}
