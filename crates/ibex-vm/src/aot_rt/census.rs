//! Diagnostic counts at public AOT entries reached through VM dispatch. Separate
//! block probes can count visits within a body, including private native calls.
//! @ref LLP 0037.000#show-the-effect-of-one-decision — distinguish native returns from bytecode continuations

use crate::abi::{CallFrame, DISPATCH_BUDGET, DISPATCH_OK, DISPATCH_THROW, IbexAotFn, VmState};
use crate::vm::Vm;
use ibex_bc::Opcode;
use std::collections::BTreeMap;
use std::io::{self, Write};

type Function = (u32, u32);
type Block = (u32, u32, u32, u32); // module, function, SSA block, bytecode PC

#[derive(Default)]
pub(crate) struct Census {
    stack: Vec<Activation>,
    rows: BTreeMap<Function, Counts>,
    blocks: BTreeMap<Block, u64>,
    // @ref LLP 0037.000#35 — count both calls and work in each range.
    completed_blocks: BTreeMap<(Block, u32), (u64, u64)>,
    previous: Option<(Block, usize)>,
    successors: BTreeMap<Block, Successors>,
    edit_row_chunks: u64,
    edit_row_columns: u64,
    relative_hits: u64,
    field_runs: u64,
    field_visits: u64,
    prefix_descents: u64,
    prefix_bytes: u64,
}

// @ref LLP 0037.000#23 — retain two destinations and one bit of
// history per source. Incomplete or nonbinary observations stay out
// of the profile. No event stream or additional guest probes.
#[derive(Default)]
struct Successors {
    ids: [u32; 2],
    hits: [u64; 2],
    last: usize,
    changes: u64,
}

impl Successors {
    fn observe(&mut self, target: u32) {
        if self.hits[0] == 0 { self.ids[0] = target; }
        let i = usize::from(target != self.ids[0]);
        if self.hits[i] == 0 { self.ids[i] = target; }
        // A third successor leaves the sum below the source count.
        if self.ids[i] != target { return; }
        self.changes = self.changes.saturating_add(u64::from(i != self.last));
        self.last = i;
        self.hits[i] = self.hits[i].saturating_add(1);
    }

    fn complete(&self, n: u64) -> bool {
        self.hits[1] != 0 && n != u64::MAX && self.hits[0].checked_add(self.hits[1]) == Some(n)
    }
}

struct Activation {
    frame: usize,
    function: Function,
    exited: bool,
    visits: BTreeMap<Block, u64>,
}

#[derive(Default)]
struct Counts {
    entries: u64,
    completed: u64,
    resumed: u64,
    throws: u64,
    pauses: u64,
    other: u64,
    exits: u64,
    first_exit_pc: Option<u32>,
    sites: BTreeMap<u32, (Opcode, u64)>,
}

impl Census {
    fn visit(&mut self, key: Block, frame: usize) {
        let hits = self.blocks.entry(key).or_default();
        *hits = hits.saturating_add(1);
        // A private callee can hit a probe without a corresponding enter.
        // Its visits still belong in the aggregate above.
        if let Some(call) = self.stack.last_mut()
            && call.frame == frame && call.function == (key.0, key.1) && !call.exited
        {
            let visits = call.visits.entry(key).or_default();
            *visits = visits.saturating_add(1);
        }
        if let Some((from, fp)) = self.previous.replace((key, frame))
            && key.2 != 0 && fp == frame && (from.0, from.1) == (key.0, key.1)
        {
            self.successors.entry(from).or_default().observe(key.2);
        }
    }

    pub(crate) fn enter(&mut self, fp: *mut CallFrame, module: u32, function: u32) {
        self.previous = None;
        let function = (module, function);
        self.rows.entry(function).or_default().entries += 1;
        self.stack.push(Activation {
            frame: fp.addr(),
            function,
            exited: false,
            visits: BTreeMap::new(),
        });
    }

    pub(crate) fn leave(&mut self, status: i32) {
        self.previous = None;
        let call = self.stack.pop().expect("unmatched AOT return");
        let counts = self.rows.entry(call.function).or_default();
        match status {
            DISPATCH_OK if call.exited => counts.resumed += 1,
            DISPATCH_OK => {
                counts.completed += 1;
                for (key, n) in call.visits {
                    let (calls, hits) = self.completed_blocks.entry((key, n.ilog2())).or_default();
                    *calls = calls.saturating_add(1);
                    *hits = hits.saturating_add(n);
                }
            }
            DISPATCH_THROW => counts.throws += 1,
            DISPATCH_BUDGET => counts.pauses += 1,
            _ => counts.other += 1,
        }
    }

    pub(crate) fn clear(&mut self) {
        debug_assert!(self.stack.is_empty());
        self.rows.clear();
        self.blocks.clear();
        self.completed_blocks.clear();
        self.previous = None;
        self.successors.clear();
        self.edit_row_chunks = 0;
        self.edit_row_columns = 0;
        self.relative_hits = 0;
        self.field_runs = 0;
        self.field_visits = 0;
        self.prefix_descents = 0;
        self.prefix_bytes = 0;
    }

    fn write(&self, output: impl Write) -> io::Result<()> {
        self.write_rows(output, "IBEX_AOT")
    }

    fn write_rows(&self, mut output: impl Write, prefix: &str) -> io::Result<()> {
        for (&(module_id, fn_id), row) in &self.rows {
            let Counts {
                entries,
                completed,
                resumed,
                throws,
                pauses,
                other,
                exits,
                first_exit_pc,
                ref sites,
            } = *row;
            let (pc, op, first_exit_hits) = match first_exit_pc {
                Some(pc) => {
                    let (op, hits) = sites[&pc];
                    (pc.to_string(), format!("{:?}", op.name()), hits)
                }
                None => ("null".into(), "null".into(), 0),
            };
            writeln!(
                output,
                r#"{prefix}_CENSUS {{"module_id":{module_id},"fn_id":{fn_id},"entries":{entries},"completed":{completed},"resumed":{resumed},"throws":{throws},"pauses":{pauses},"other":{other},"exits":{exits},"first_exit_pc":{pc},"first_exit_op":{op},"first_exit_hits":{first_exit_hits}}}"#
            )?;
        }
        // @ref LLP 0037.000#19 — keep the original entry rows together, then list all observed PCs.
        for (&(module_id, fn_id), row) in &self.rows {
            for (&pc, &(op, hits)) in &row.sites {
                writeln!(
                    output,
                    r#"{prefix}_EXIT {{"module_id":{module_id},"fn_id":{fn_id},"pc":{pc},"op":{:?},"hits":{hits}}}"#,
                    op.name()
                )?;
            }
        }
        if self.prefix_descents != 0 {
            let (descents, bytes) = (self.prefix_descents, self.prefix_bytes);
            writeln!(output, r#"{prefix}_MAP_PREFIX {{"descents":{descents},"bytes":{bytes}}}"#)?;
        }
        if self.field_runs != 0 {
            let (runs, visits) = (self.field_runs, self.field_visits);
            writeln!(output, r#"{prefix}_FIELD_RUN {{"runs":{runs},"visits":{visits}}}"#)?;
        }
        for (&((module_id, fn_id, block, pc), shift), &(calls, hits)) in &self.completed_blocks {
            let min_hits = 1u64 << shift;
            writeln!(
                output,
                r#"{prefix}_BLOCK_BUCKET {{"module_id":{module_id},"fn_id":{fn_id},"block":{block},"pc":{pc},"min_hits":{min_hits},"calls":{calls},"hits":{hits}}}"#
            )?;
        }
        for (&key, &hits) in &self.blocks {
            let (module_id, fn_id, block, pc) = key;
            let order = if let Some(row) = self.successors.get(&key).filter(|r| r.complete(hits)) {
                let [a, b] = row.ids;
                let first = row.hits[0];
                let changes = row.changes;
                format!(r#","successors":[{a},{b}],"first_hits":{first},"changes":{changes}"#)
            } else { String::new() };
            writeln!(
                output,
                r#"{prefix}_BLOCK {{"module_id":{module_id},"fn_id":{fn_id},"block":{block},"pc":{pc},"hits":{hits}{order}}}"#
            )?;
        }
        Ok(())
    }
}

impl Vm {
    // @ref LLP 0037.000#27 — distinguish the first slice from cumulative
    // execution. A partial block history must never look like training data.
    pub(super) fn write_first_pause(&self, mut output: impl Write) -> io::Result<()> {
        self.aot_census.write_rows(&mut output, "IBEX_AOT_FIRST_PAUSE")?;
        let spent = self.fuel_spent();
        let entered = self.aot_census.rows.len();
        writeln!(
            output,
            r#"IBEX_AOT_FIRST_PAUSE_END {{"fuel_spent":{spent},"entered_functions":{entered}}}"#
        )
    }

    /// @ref LLP 0037.000.000#4 — compare logical continuations without
    /// exposing addresses or guest payloads. Innermost first. Each parent
    /// PC is the saved return address, not a replay of the call instruction.
    pub(super) fn write_pause(&self, mut output: impl Write) -> io::Result<()> {
        let frames = &self.roots.frames[..self.roots.active_frames];
        let mut ip = self.state.cur_ip;
        write!(output, "IBEX_AOT_PAUSE {} {}", self.fuel_spent(), self.state.pad0)?;
        for frame in frames.iter().rev() {
            let id = frame.module_id();
            let pc = self.modules.get(id as usize)
                .and_then(|m| m.funcs.get(frame.fn_id as usize))
                .filter(|fm| !fm.code.is_null())
                .and_then(|fm| (ip as usize).checked_sub(fm.code as usize))
                .and_then(|offset| u32::try_from(offset).ok())
                .ok_or_else(|| io::Error::other("unbound suspended frame"))?;
            write!(
                output,
                " {id}/{}/{pc}/{}/{}/{}/{}",
                frame.fn_id, frame.dst_reg, frame.argc, frame.num_regs, frame.call_len
            )?;
            ip = frame.saved_ip;
        }
        writeln!(output)
    }

    /// Emit one JSON line per observed public AOT entry point, then one per
    /// observed exit site and probed block, then a summary. Call between turns. A template
    /// reset clears the rows because the same module id can denote new code.
    pub fn write_aot_census(&self, mut output: impl Write) -> io::Result<()> {
        self.aot_census.write(&mut output)?;
        // The standalone reader accepts a single complete module-zero run.
        // Record the same bytecode identity used by the AOT binding table.
        if !self.aot_census.blocks.is_empty()
            && let [module] = &self.modules[..]
        {
            let ibc = super::fnv1a64(&module.bytes);
            let rows = self.aot_census.blocks.len();
            writeln!(
                output,
                r#"IBEX_AOT_BLOCK_END {{"ibc":{ibc},"rows":{rows}}}"#
            )?;
        }
        let bound = self
            .modules
            .iter()
            .flat_map(|m| m.funcs.iter())
            .filter(|f| f.aot_fn.is_some())
            .count();
        let entered = self.aot_census.rows.len();
        let chunks = self.aot_census.edit_row_chunks;
        let columns = self.aot_census.edit_row_columns;
        let proof = match self.aot_census.relative_hits {
            0 => String::new(),
            hits => format!(r#","relative_hits":{hits}"#),
        };
        writeln!(
            output,
            r#"IBEX_AOT_SUMMARY {{"bound":{bound},"entered_functions":{entered},"edit_row_chunks":{chunks},"edit_row_columns":{columns}{proof}}}"#
        )
    }
}

// @ref LLP 0037.000#21 — private native calls can visit blocks without a public entry.
// SAFETY: the instrumented standalone body owns the active VM. The probe
// touches only host counters and cannot reenter the VM or trigger guest GC.
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_census_block(state: *mut VmState, fn_id: u32, block: u32, pc: u32) {
    let module = unsafe { (*state).cur_module_id };
    let frame = unsafe { (*state).fp.addr() };
    let census = unsafe { &mut (*(*state).vm_ptr.cast::<Vm>()).aot_census };
    census.visit((module, fn_id, block, pc), frame);
}

// SAFETY: dispatch calls after a successful row chunk on the active VM.
#[cfg(feature = "ssa-abi")]
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_census_edit_row(state: *mut VmState, n: u32) {
    let census = unsafe { &mut (*(*state).vm_ptr.cast::<Vm>()).aot_census };
    census.edit_row_chunks += 1;
    census.edit_row_columns += u64::from(n);
}

// @ref LLP 0037.000#95 — distinguish reuse from slow proof construction.
// SAFETY: the successful getter owns the VM and cannot reenter guest code.
#[cfg(ibex_relative_getter)]
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_census_relative_hit(state: *mut VmState) {
    let census = unsafe { &mut (*(*state).vm_ptr.cast::<Vm>()).aot_census };
    census.relative_hits += 1;
}

// @ref LLP 0037.000#29 — only completed reentry runs, independent of SSA probes.
// SAFETY: dispatch still owns the active VM and the helper cannot call guest code.
#[cfg(feature = "ssa-abi")]
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_census_field_run(state: *mut VmState, n: u32) {
    let census = unsafe { &mut (*(*state).vm_ptr.cast::<Vm>()).aot_census };
    census.field_runs += 1;
    census.field_visits += u64::from(n);
}

// @ref LLP 0037.000#47 — count only completed descents, independent of SSA entries.
// SAFETY: dispatch owns the active VM. No guest code or GC can run here.
#[cfg(feature = "ssa-abi")]
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_census_map_prefix(state: *mut VmState, n: u32) {
    let census = unsafe { &mut (*(*state).vm_ptr.cast::<Vm>()).aot_census };
    census.prefix_descents += 1;
    census.prefix_bytes += u64::from(n);
}

// Keep the registered entry pointer intact. Generated code guards its fast paths
// with exact pointer comparisons. Neither borrow may span a reentrant call.
// SAFETY: the C caller owns the active VM and has prepared this frame for entry.
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_census_call(
    entry: IbexAotFn,
    state: *mut VmState,
    fp: *mut CallFrame,
    out: *mut u64,
) -> i32 {
    unsafe {
        (*(*state).vm_ptr.cast::<Vm>())
            .aot_census
            .enter(fp, (*fp).module_id(), (*fp).fn_id);
        let status = entry(state, fp, out);
        (*(*state).vm_ptr.cast::<Vm>()).aot_census.leave(status);
        status
    }
}

// SAFETY: called on entry to C dispatch with a verified instruction pointer.
// Only resuming the *same frame* ends native execution. An interpreted child,
// even a recursive call to the same function, may return to its native caller.
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_census_interpret(state: *mut VmState, fp: *mut CallFrame, ip: *const u8) {
    let census = unsafe { &mut (*(*state).vm_ptr.cast::<Vm>()).aot_census };
    census.previous = None;
    let Some(call) = census.stack.last_mut() else {
        return;
    };
    if call.frame != fp.addr() || call.exited {
        return;
    }
    let frame = unsafe { &*fp };
    if call.function != (frame.module_id(), frame.fn_id) {
        return;
    }
    call.exited = true;
    let row = census.rows.entry(call.function).or_default();
    row.exits += 1;
    let code = unsafe { (*(*state).funcs.add(call.function.1 as usize)).code };
    let pc = ip.addr().wrapping_sub(code.addr()) as u32;
    let op = Opcode::from_u8(unsafe { *ip }).expect("verified opcode");
    row.first_exit_pc.get_or_insert(pc);
    row.sites.entry(pc).or_insert((op, 0)).1 += 1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::{DISPATCH_OOM, IBEX_AOT_ABI_VERSION};
    use crate::aot_rt::fnv1a64;
    use crate::jit_rt::ibex_jit_deopt_to_interp;
    use crate::vm::{RunOutcome, VmConfig};
    use ibex_bc::{Emitter, FuncBuild, ModuleBuilder};
    use ibex_value::Value;

    unsafe extern "C" fn native(_: *mut VmState, _: *mut CallFrame, out: *mut u64) -> i32 {
        unsafe { *out = Value::from_f64(42.0).raw() };
        DISPATCH_OK
    }

    unsafe extern "C" fn exit_at_entry(
        state: *mut VmState,
        fp: *mut CallFrame,
        out: *mut u64,
    ) -> i32 {
        unsafe { ibex_jit_deopt_to_interp(state, fp, 0, out) }
    }

    unsafe extern "C" fn exit_at_return(
        state: *mut VmState,
        fp: *mut CallFrame,
        out: *mut u64,
    ) -> i32 {
        unsafe {
            *(*fp).regs = Value::from_f64(42.0).raw();
            ibex_jit_deopt_to_interp(state, fp, Opcode::LoadI32.byte_len() as u32, out)
        }
    }

    fn module() -> Vec<u8> {
        let mut mb = ModuleBuilder::new();
        let mut add = |name: &str, code: Emitter| {
            let name_str = mb.intern_string(name);
            mb.add_function(FuncBuild {
                name_str,
                num_regs: 3,
                num_params: 0,
                num_ics: 0,
                num_upvalues: 0,
                flags: 0,
                code: code.finish(),
                handlers: vec![],
            })
        };
        let mut child = Emitter::new();
        child.emit_u8_i32(Opcode::LoadI32, 0, 42);
        child.emit_u8(Opcode::Ret, 0);
        let id = add("child", child);
        let mut caller = Emitter::new();
        caller.emit_u8_u16_u8(Opcode::NewClosure, 0, id, 0);
        caller.emit_u8_u8_u8(Opcode::Call, 1, 0, 0);
        caller.emit_u8(Opcode::Ret, 1);
        let main = add("main", caller);
        mb.set_entry(main.into());
        mb.finish()
    }

    #[test]
    fn deopt_before_native_child_is_a_resume_and_preserves_entry_identity() {
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let ibc = module();
        let hash = fnv1a64(&ibc);
        for child in [native as IbexAotFn, exit_at_return] {
            let table: [Option<IbexAotFn>; 2] = [Some(child), Some(exit_at_entry)];
            let result = vm
                .run_aot_module(ibc.clone(), hash, IBEX_AOT_ABI_VERSION, &table)
                .unwrap();
            assert_eq!(result.as_f64(), Some(42.0));
            assert!(std::ptr::fn_addr_eq(
                vm.current_module().unwrap().funcs[0].aot_fn.unwrap(),
                child
            ));
        }
        let rows = &vm.aot_census.rows;
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[&(0, 0)].completed, 1);
        assert_eq!(rows[&(0, 0)].exits, 0);
        for module in 0..2 {
            let caller = &rows[&(module, 1)];
            assert_eq!(caller.completed, 0);
            assert_eq!(caller.resumed, 1);
            assert_eq!(caller.first_exit_pc, Some(0));
            assert_eq!(caller.sites[&0], (Opcode::NewClosure, 1));
        }
        assert_eq!(rows[&(1, 0)].resumed, 1);
        assert_eq!(rows[&(1, 0)].first_exit_pc, Some(6));
        assert_eq!(rows[&(1, 0)].sites[&6], (Opcode::Ret, 1));
    }

    #[test]
    fn exit_sites_sort_by_pc_and_preserve_the_first_observed_exit_until_reset() {
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let bytes = module();
        let hash = fnv1a64(&bytes);
        vm.load_module(bytes).unwrap();
        for child in [exit_at_return as IbexAotFn, exit_at_entry, exit_at_return] {
            vm.register_aot_functions(hash, IBEX_AOT_ABI_VERSION, &[Some(child), None])
                .unwrap();
            let RunOutcome::Completed(result) = vm.run_loaded_module_stepped().unwrap() else {
                panic!("unexpected pause")
            };
            assert_eq!(result.as_f64(), Some(42.0));
        }
        let mut output = Vec::new();
        vm.write_aot_census(&mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            [
                r#"IBEX_AOT_CENSUS {"module_id":0,"fn_id":0,"entries":3,"completed":0,"resumed":3,"throws":0,"pauses":0,"other":0,"exits":3,"first_exit_pc":6,"first_exit_op":"Ret","first_exit_hits":2}"#,
                r#"IBEX_AOT_EXIT {"module_id":0,"fn_id":0,"pc":0,"op":"LoadI32","hits":1}"#,
                r#"IBEX_AOT_EXIT {"module_id":0,"fn_id":0,"pc":6,"op":"Ret","hits":2}"#,
                r#"IBEX_AOT_SUMMARY {"bound":1,"entered_functions":1,"edit_row_chunks":0,"edit_row_columns":0}"#,
            ]
        );
        vm.aot_census.clear();
        let mut output = Vec::new();
        vm.aot_census.write(&mut output).unwrap();
        assert!(output.is_empty());
    }

    #[test]
    fn only_complete_same_frame_successor_sequences_are_reported() {
        let mut c = Census::default();
        let source = (0, 1, 2, 5);
        for next in [4, 3, 3, 4, 4] {
            c.visit(source, 7);
            c.visit((0, 1, next, 12), 7);
        }
        let row = &c.successors[&source];
        assert_eq!(row.ids, [4, 3]);
        assert_eq!(row.hits, [3, 2]);
        assert_eq!(row.changes, 2);
        assert!(row.complete(5));
        let mut out = Vec::new();
        c.write(&mut out).unwrap();
        assert!(String::from_utf8(out).unwrap().contains(
            r#""successors":[4,3],"first_hits":3,"changes":2"#));
        for (key, fp) in [
            ((0, 1, 3, 12), 8), ((1, 1, 3, 12), 7), ((0, 2, 3, 12), 7),
            ((0, 1, 0, 0), 7), ((0, 1, 5, 14), 7),
        ] {
            c.visit(source, 7);
            c.visit(key, fp);
        }
        assert_eq!(c.successors[&source].hits, [3, 2]);
        assert!(!c.successors[&source].complete(c.blocks[&source]));
        c.clear();
        assert!(c.previous.is_none() && c.successors.is_empty());
    }

    #[test]
    fn block_buckets_keep_completed_activations_separate() {
        let mut c = Census::default();
        let outer = std::ptr::null_mut::<CallFrame>();
        let inner = std::ptr::dangling_mut::<CallFrame>();
        let key = (0, 3, 1, 19);
        c.enter(outer, 0, 3);
        c.visit(key, outer.addr());
        for (n, status, exited) in [
            (7, DISPATCH_OK, false),
            (4, DISPATCH_OK, false),
            (8, DISPATCH_OK, false),
            (9, DISPATCH_OK, true),
            (8, DISPATCH_BUDGET, false),
            (8, DISPATCH_THROW, false),
        ] {
            c.enter(inner, 0, 3);
            for _ in 0..n {
                c.visit(key, inner.addr());
            }
            c.stack.last_mut().unwrap().exited = exited;
            c.leave(status);
        }
        c.visit(key, inner.addr()); // private recursive frame
        c.visit((1, 3, 1, 19), outer.addr());
        c.visit(key, outer.addr());
        c.leave(DISPATCH_OK);
        assert_eq!(c.blocks[&key], 47);
        assert_eq!(c.completed_blocks.len(), 3);
        assert_eq!(c.completed_blocks[&(key, 1)], (1, 2));
        assert_eq!(c.completed_blocks[&(key, 2)], (2, 11));
        assert_eq!(c.completed_blocks[&(key, 3)], (1, 8));
        let mut output = Vec::new();
        c.write(&mut output).unwrap();
        assert!(String::from_utf8(output).unwrap().contains(
            r#"IBEX_AOT_BLOCK_BUCKET {"module_id":0,"fn_id":3,"block":1,"pc":19,"min_hits":4,"calls":2,"hits":11}"#
        ));
        c.clear();
        assert!(c.completed_blocks.is_empty());
    }

    #[test]
    fn block_probes_track_private_bodies_by_module_and_saturate_until_reset() {
        unsafe extern "C" fn instrumented(
            state: *mut VmState,
            fp: *mut CallFrame,
            out: *mut u64,
        ) -> i32 {
            unsafe {
                // Main enters through dispatch. Its private child has no entry row.
                ibex_census_block(state, 1, 0, 0);
                ibex_census_block(state, 0, 1, 6);
                ibex_census_block(state, 0, 1, 6);
                native(state, fp, out)
            }
        }

        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let bytes = module();
        let hash = fnv1a64(&bytes);
        vm.aot_census.blocks.insert((0, 0, 1, 6), u64::MAX - 1);
        for module in 0..2 {
            vm.run_aot_module(
                bytes.clone(),
                hash,
                IBEX_AOT_ABI_VERSION,
                &[None, Some(instrumented)],
            )
            .unwrap();
            assert_eq!(vm.aot_census.rows[&(module, 1)].completed, 1);
            assert!(!vm.aot_census.rows.contains_key(&(module, 0)));
        }
        let mut partial = Vec::new();
        vm.write_first_pause(&mut partial).unwrap();
        let partial = String::from_utf8(partial).unwrap();
        assert!(partial.contains("IBEX_AOT_FIRST_PAUSE_BLOCK "));
        assert!(partial.contains("IBEX_AOT_FIRST_PAUSE_BLOCK_BUCKET "));
        assert!(!partial.contains("IBEX_AOT_BLOCK"));
        let mut output = Vec::new();
        vm.write_aot_census(&mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert_eq!(
            text.lines()
                .filter(|line| line.starts_with("IBEX_AOT_BLOCK "))
                .collect::<Vec<_>>(),
            [
                r#"IBEX_AOT_BLOCK {"module_id":0,"fn_id":0,"block":1,"pc":6,"hits":18446744073709551615}"#,
                r#"IBEX_AOT_BLOCK {"module_id":0,"fn_id":1,"block":0,"pc":0,"hits":1}"#,
                r#"IBEX_AOT_BLOCK {"module_id":1,"fn_id":0,"block":1,"pc":6,"hits":2}"#,
                r#"IBEX_AOT_BLOCK {"module_id":1,"fn_id":1,"block":0,"pc":0,"hits":1}"#,
            ]
        );
        vm.aot_census.clear();
        assert!(vm.aot_census.blocks.is_empty());
    }

    #[test]
    fn recursive_exit_through_interpreted_callback_leaves_outer_call_native() {
        // Only f(0) exits. The bytecode for g calls f recursively while the
        // original f(1) still has a native return address on the stack.
        unsafe extern "C" fn recursive(
            state: *mut VmState,
            fp: *mut CallFrame,
            out: *mut u64,
        ) -> i32 {
            if Value(unsafe { *(*fp).regs }).as_f64() == Some(0.0) {
                return unsafe { exit_at_entry(state, fp, out) };
            }
            let mut vm = unsafe { crate::slow::vm_from_state(state) };
            let g = vm.get_global("g");
            let result = vm.call_value(g, Value::UNDEFINED, &[]).unwrap();
            unsafe { *out = result.raw() };
            DISPATCH_OK
        }
        let bytes = ibex_compile::compile_source(
            "function f(n) { return n ? g() : 40 } function g() { return f(0)+2 } f(1);",
            &ibex_compile::CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let hash = fnv1a64(&bytes);
        vm.run_aot_module(
            bytes,
            hash,
            IBEX_AOT_ABI_VERSION,
            &[None, Some(recursive), None],
        )
        .unwrap();
        let row = &vm.aot_census.rows[&(0, 1)];
        assert_eq!(
            (row.entries, row.completed, row.resumed, row.exits),
            (2, 1, 1, 1)
        );
    }

    #[test]
    fn budget_stop_after_exit_counts_once_and_resume_adds_no_entry() {
        let mut vm = Vm::new(VmConfig {
            fuel_budget: 1,
            ..Default::default()
        })
        .unwrap();
        let bytes = module();
        let hash = fnv1a64(&bytes);
        vm.load_module(bytes).unwrap();
        vm.register_aot_functions(
            hash,
            IBEX_AOT_ABI_VERSION,
            &[Some(native), Some(exit_at_entry)],
        )
        .unwrap();
        assert!(matches!(
            vm.run_loaded_module_stepped().unwrap(),
            RunOutcome::OutOfFuel
        ));
        let mut snapshot = Vec::new();
        vm.write_first_pause(&mut snapshot).unwrap();
        let snapshot = String::from_utf8(snapshot).unwrap();
        assert!(snapshot.starts_with("IBEX_AOT_FIRST_PAUSE_CENSUS "));
        assert!(snapshot.contains("IBEX_AOT_FIRST_PAUSE_EXIT "));
        assert!(snapshot.ends_with(
            "IBEX_AOT_FIRST_PAUSE_END {\"fuel_spent\":1,\"entered_functions\":1}\n"
        ));
        let RunOutcome::Completed(v) = vm.resume_with_fuel(50).unwrap() else {
            panic!("second pause")
        };
        assert_eq!(v.as_f64(), Some(42.0));
        let row = &vm.aot_census.rows[&(0, 1)];
        assert_eq!((row.exits, row.sites[&0].1, row.pauses), (1, 1, 1));
        assert_eq!(row.completed + row.resumed + row.throws + row.other, 0);
        assert!(vm.aot_census.stack.is_empty());
    }

    #[test]
    fn interpreted_only_is_distinct_from_no_measurement() {
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let bytes = module();
        let hash = fnv1a64(&bytes);
        vm.run_aot_module(bytes, hash, IBEX_AOT_ABI_VERSION, &[None, None])
            .unwrap();
        let mut output = Vec::new();
        vm.write_aot_census(&mut output).unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap().trim_end(),
            r#"IBEX_AOT_SUMMARY {"bound":0,"entered_functions":0,"edit_row_chunks":0,"edit_row_columns":0}"#
        );
    }

    #[test]
    fn nested_statuses_and_machine_readable_counts() {
        let mut census = Census::default();
        let fp = std::ptr::null_mut();
        census.enter(fp, 0, 5);
        for status in [DISPATCH_THROW, DISPATCH_BUDGET, DISPATCH_OOM] {
            census.enter(fp, 0, 5);
            census.leave(status);
        }
        census.leave(DISPATCH_OK);
        let mut output = Vec::new();
        census.write(&mut output).unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap().trim_end(),
            r#"IBEX_AOT_CENSUS {"module_id":0,"fn_id":5,"entries":4,"completed":1,"resumed":0,"throws":1,"pauses":1,"other":1,"exits":0,"first_exit_pc":null,"first_exit_op":null,"first_exit_hits":0}"#
        );
    }
}
