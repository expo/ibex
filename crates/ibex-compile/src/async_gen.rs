//! ES2024 `async function*` (AsyncGenerator) and `for await (... of ...)` lowering.
//!
//! Builds directly on the unified resumable state machine (`resumable.rs`):
//! - The outer `async function*` returns `{ next, return, throw, [Symbol.asyncIterator] }`.
//!   Each method adds a request and returns its promise.
//! - The driver runs the body in the frame of `next` or of the promise job. It registers itself
//!   as the callback of an await, and it settles the request on a yield.

use ibex_bc::{LiteralConst, Opcode};
use oxc_ast::ast::*;

use crate::{
    CompileError, Result,
    ir::Label,
    lower::{Control, Finally, Lower},
    resumable::{AWAIT_RETURN, COMPLETED},
    scope::{SynthId, Unit},
};

// The request record is an array: the promise of the active request, the first and the last
// queued request, the driver and its rejection callback. A queued request is an array
// `[mode, value, promise, next]`.
// @ref LLP 0005.003#step-1--reverse-pipeline-direct-lowering-green-at-every-step — `ibex-vm` reads the same slots (`promise/async_gen.rs`)
const ACTIVE: u8 = 0;
const DRIVER: u8 = 3;
const REQUEST: u16 = 601;
const AWAIT: u16 = 602;
const SETTLE: u16 = 603;

/// Where the driver of an async generator leaves its body.
#[derive(Clone, Copy)]
pub(crate) struct AsyncGenExits {
    /// Holds the awaited value or the iterator result.
    pub out: u8,
    /// Selects the code for the current state, the input and the mode.
    pub dispatch: Label,
    /// Awaits `out`.
    pub awaits: Label,
    /// Fulfills the active request with `out`.
    pub fulfill: Label,
    /// Rejects the active request with the input.
    pub reject: Label,
}

impl<'m, 's, 'a> Lower<'m, 's, 'a> {
    /// Create the request record before the driver captures it.
    pub(crate) fn new_async_gen_record(&mut self) -> Result<()> {
        let record = self.synth_reg(SynthId::AsyncGenRecord(self.id))?;
        let mark = self.mark();
        let empty = self.alloc()?;
        self.emit(Opcode::LoadUndef, &[empty]);
        self.emit_u16(Opcode::NewArray, record, 5);
        for _ in 0..DRIVER {
            self.emit(Opcode::ArrayPush, &[record, empty]);
        }
        self.release(mark);
        Ok(())
    }

    /// Emit the outer `{ next, return, throw, [Symbol.asyncIterator] }` AsyncGenerator object.
    pub(crate) fn compile_async_gen_outer(&mut self, driver: u8) -> Result<()> {
        let helpers = self.analysis.async_gen_helpers.unwrap();
        let record = self.synth_reg(SynthId::AsyncGenRecord(self.id))?;
        self.emit(Opcode::ArrayPush, &[record, driver]);
        let rejected = self.alloc()?;
        let [a, b] = (self.fn_base + self.analysis.async_helpers.unwrap().rejected).to_le_bytes();
        self.emit(Opcode::NewClosure1, &[rejected, a, b, driver]);
        self.emit(Opcode::ArrayPush, &[record, rejected]);

        let iter = self.alloc()?;
        let methods = [("next", helpers.next), ("return", helpers.ret), ("throw", helpers.throw)];
        self.pools.object()?;
        let fields = methods.map(|(key, _)| (self.module.intern_string(key), LiteralConst::Undefined));
        let template = self.module.add_obj_template(fields.into());
        self.emit_u16(Opcode::NewObjectWithBuffer, iter, template);
        for (slot, (_, id)) in methods.into_iter().enumerate() {
            let method = self.alloc()?;
            let [a, b] = (self.fn_base + id).to_le_bytes();
            self.emit(Opcode::NewClosure1, &[method, a, b, record]);
            self.emit(Opcode::PutOwnBySlot, &[iter, slot as u8, method]);
        }

        // iter[Symbol.asyncIterator] = iter_self
        let sym = self.alloc()?;
        self.get_global_prop(sym, "Symbol")?;
        let sym_ai = self.alloc()?;
        self.get_id(sym_ai, sym, "asyncIterator")?;
        let iter_self = self.alloc()?;
        let [a, b] = (self.fn_base + self.analysis.gen_helpers.unwrap().iter_self).to_le_bytes();
        self.emit(Opcode::NewClosure, &[iter_self, a, b, 0]);
        self.emit(Opcode::PutByVal, &[iter, sym_ai, iter_self]);

        let ign = self.alloc()?;
        self.call_builtin(ign, 503, &[iter])?; // SetGeneratorProto
        self.emit(Opcode::Ret, &[iter]);
        Ok(())
    }

    /// Compile `next`, `return` and `throw`: `fn(value: r0)`, upval[0] = request record.
    pub(crate) fn compile_async_gen_helper(&mut self, unit: Unit<'a>) -> Result<()> {
        let mode_val = match unit {
            Unit::AsyncGenNext => 0.0,
            Unit::AsyncGenThrow => 1.0,
            Unit::AsyncGenReturn => 2.0,
            _ => unreachable!(),
        };
        let active = self.alloc()?;
        let record = self.alloc_n(3)?;
        let (value, mode) = (record + 1, record + 2);
        self.emit(Opcode::GetUpval, &[record, 0]);
        self.emit(Opcode::GetByIdx, &[active, record, ACTIVE]);
        self.mov(value, 0);
        self.number(mode, mode_val)?;
        // An active request keeps this one in the queue.
        let promise = self.alloc()?;
        self.call_builtin(promise, REQUEST, &[record, value, mode])?;
        let queued = self.ir.label();
        self.ir.branch(Opcode::JTrue, &[active], queued);
        let driver = self.alloc()?;
        self.emit(Opcode::GetByIdx, &[driver, record, DRIVER]);
        let ignored = self.alloc()?;
        // The driver throws only if it cannot run, for example at the stack limit. The request
        // must not stay active then, because it would block all later requests.
        let [try_start, try_end, failed] = std::array::from_fn(|_| self.ir.label());
        self.ir.bind(try_start);
        self.emit(Opcode::Call2, &[ignored, driver, value, mode]);
        self.ir.bind(try_end);
        self.ir.bind(queued);
        self.emit(Opcode::Ret, &[promise]);
        self.ir.bind(failed);
        self.ir.handler(try_start, try_end, failed, ignored);
        self.emit(Opcode::LoadUndef, &[active]);
        self.emit(Opcode::PutByIdx, &[record, active, ACTIVE]);
        self.emit(Opcode::Throw, &[ignored]);
        Ok(())
    }

    /// Emit the shared exits of an async generator driver. Each one ends the job, unless the
    /// queue has a request.
    pub(crate) fn emit_async_gen_exits(&mut self, outer_id: u16) -> Result<()> {
        let exits = self.resumable.as_ref().unwrap().async_gen.unwrap();
        let record = self.synth_reg(SynthId::AsyncGenRecord(outer_id))?;
        let (input, mode) = (0, 1);
        let mark = self.mark();
        let exception = self.alloc()?;
        let next = self.alloc()?;

        // The body can catch an error from reading `constructor` of the awaited promise.
        let try_start = self.ir.label();
        let try_end = self.ir.label();
        let caught = self.ir.label();
        self.ir.bind(exits.awaits);
        self.ir.bind(try_start);
        self.call_builtin(next, AWAIT, &[record, exits.out])?;
        self.emit(Opcode::RetUndef, &[]);
        self.ir.bind(try_end);
        self.ir.bind(caught);
        self.ir.handler(try_start, try_end, caught, exception);
        self.mov(input, exception);
        self.emit(Opcode::LoadOne, &[mode]);
        self.ir.jump(exits.dispatch);

        // Settling can read a `then` getter that calls next(). The builtin takes a request
        // from the queue only after that, so the new request runs exactly once.
        let settled = self.ir.label();
        self.ir.bind(exits.reject);
        self.call_builtin(next, SETTLE, &[record, input, mode])?;
        self.ir.jump(settled);
        self.ir.bind(exits.fulfill);
        self.call_builtin(next, SETTLE, &[record, exits.out])?;
        self.ir.bind(settled);
        let more = self.ir.label();
        self.ir.branch(Opcode::JTrue, &[next], more);
        self.emit(Opcode::RetUndef, &[]);
        self.ir.bind(more);
        self.emit(Opcode::GetByIdx, &[mode, next, 0]);
        self.emit(Opcode::GetByIdx, &[input, next, 1]);
        self.ir.jump(exits.dispatch);
        self.release(mark);
        Ok(())
    }

    /// Resume a `return` request at the start or after completion. Its value does not go
    /// through the body.
    pub(crate) fn emit_async_gen_return(&mut self, outer_id: u16, state: u8) -> Result<()> {
        let exits = self.resumable.as_ref().unwrap().async_gen.unwrap();
        let other = self.ir.label();
        self.ir.branch(Opcode::JStrictNeqI8, &[state, AWAIT_RETURN as u8], other);
        self.number(state, f64::from(COMPLETED))?;
        self.store_synth(SynthId::ResumableState(outer_id), state)?;
        self.ir.branch(Opcode::JStrictEqI8, &[1, 1], exits.reject);
        self.emit_iter_result(exits.out, 0, true)?;
        self.ir.jump(exits.fulfill);
        self.ir.bind(other);
        Ok(())
    }

    /// Direct AST/IR lowering of `for await (lhs of iterable)` inside async / async-generator functions.
    pub(crate) fn for_await(&mut self, statement: &ForOfStatement<'a>) -> Result<()> {
        if !self.is_resumable() {
            return Err(CompileError::new(
                "for await is only valid inside async functions or async generators",
            ));
        }
        let spill_mark = self.spill_mark();
        let mark = self.mark();
        if let Some(scope) = statement.scope_id.get() {
            self.enter_scope(scope)?;
        }
        let iterable = self.expr(&statement.right)?;
        let (iterator, next, done, from_sync) = self.open_async_iterator(iterable)?;
        let iter_s = self.spill(iterator)?;
        let next_s = self.spill(next)?;
        let done_s = self.spill(done)?;
        let sync_s = self.spill(from_sync)?;

        let try_start = self.ir.label();
        let top = self.ir.label();
        let try_end = self.ir.label();
        let exceptional = self.ir.label();
        let body = self.ir.label();
        let step_failed = self.ir.label();
        let final_entry = self.ir.label();
        let end = self.ir.label();

        let exception = self.alloc()?;
        let kind = self.alloc()?;
        let saved_val = self.alloc()?;
        let kind_slot = self.alloc_spill_slot();
        let value_slot = self.alloc_spill_slot();

        let depth_before = self.finalizers.len();
        self.finalizers.push(Finally {
            entry: final_entry,
            kind,
            value: saved_val,
            kind_slot: Some(kind_slot),
            value_slot: Some(value_slot),
            actions: Vec::new(),
        });
        let depth_after = self.finalizers.len();
        let labels = std::mem::take(&mut self.pending_labels);
        self.controls.push(Control {
            labels,
            break_to: end,
            continue_to: Some(top),
            break_finally_depth: depth_before,
            continue_finally_depth: depth_after,
            unlabeled_break: true,
        });

        self.ir.bind(top);
        let step_mark = self.mark();
        let value = self.alloc()?;
        let temps = self.mark();

        let cur_iter = self.alloc()?;
        let cur_next = self.alloc()?;
        self.load_spill(cur_iter, iter_s)?;
        self.load_spill(cur_next, next_s)?;
        let raw_result = self.alloc()?;
        self.call_registers(raw_result, cur_next, Some(cur_iter), &[])?;

        // ES2024 §27.1.4.2.1 + §27.1.4.4 AsyncFromSyncIteratorContinuation:
        // When adapting a sync iterator, synchronously unwrap { done, value } and wrap
        // PromiseResolve(%Promise%, value) -> out_promise BEFORE the outer Await.
        let adapt = self.mark();
        let is_sync = self.alloc()?;
        self.load_spill(is_sync, sync_s)?;
        let await_result = self.ir.label();
        self.ir.branch(Opcode::JFalse, &[is_sync], await_result);
        self.require_object(raw_result, "Iterator result is not an object")?;
        // Keep the builtin arguments adjacent while reading done first.
        let sync_val = self.alloc()?;
        let sync_done = self.alloc()?;
        self.get_id(sync_done, raw_result, "done")?;
        self.get_id(sync_val, raw_result, "value")?;
        // Record sync_done BEFORE awaiting out_promise so a rejected yielded promise triggers
        // AsyncIteratorClose(syncIterator) when !done, and skips it when done.
        self.store_spill(done_s, sync_done)?;
        self.ir.bind(try_start);
        self.call_builtin(raw_result, 572, &[sync_val, sync_done])?;

        self.release(adapt);
        self.ir.bind(await_result);
        let result = 0; // Use the resume input in place until the binding starts.
        self.emit_suspend_reg_mode(raw_result, result, statement.span.start, true)?;
        self.require_object(result, "Iterator result is not an object")?;
        let is_done = self.alloc()?;
        self.get_id(is_done, result, "done")?;
        self.ir.branch(Opcode::JTrue, &[is_done], end);
        self.get_id(value, result, "value")?;

        self.release(temps);
        self.ir.bind(body);
        self.for_of_body(statement, value, step_mark)?;
        self.ir.jump(top);
        self.ir.bind(try_end);

        // @ref LLP 0005.003#step-1--reverse-pipeline-direct-lowering-green-at-every-step — for-await cleanup regions
        // The step reads the saved done flag only on failure. It stays
        // true for async iterators. A rejected sync value may need close.
        self.ir.bind(step_failed);
        self.ir.handler(try_start, body, step_failed, exception);
        let done = self.alloc()?;
        self.load_spill(done, done_s)?;
        let rethrow = self.ir.label();
        self.ir.branch(Opcode::JTrue, &[done], rethrow);
        // The adapter closes the sync iterator itself, without an await.
        let failed = self.alloc()?;
        self.load_spill(failed, iter_s)?;
        self.iterator_close(failed, done, true)?;
        self.ir.bind(rethrow);
        self.emit(Opcode::Throw, &[exception]);

        // Binding and body failures always close the iterator.
        self.ir.bind(exceptional);
        self.ir.handler(body, try_end, exceptional, exception);
        self.store_spill(value_slot, exception)?;
        let tmp = self.alloc()?;
        self.number(tmp, -1.0)?;
        self.store_spill(kind_slot, tmp)?;

        // AsyncIteratorClose pad
        self.ir.bind(final_entry);
        self.controls.pop();
        let context = self.finalizers.pop().unwrap();
        let close_iter = self.alloc()?;
        self.load_spill(close_iter, iter_s)?;
        let kind_val = self.alloc()?;
        self.load_spill(kind_val, kind_slot)?;

        let tag = self.alloc()?;
        let on_throw = self.ir.label();
        self.number(tag, -1.0)?;
        self.ir.branch(Opcode::JStrictEq, &[kind_val, tag], on_throw);

        self.async_iterator_close(close_iter, Some(sync_s), false, statement.span.start)?;
        // @ref LLP 0019.003#47-node-and-web-streams — awaiting return()
        // can resume in a fresh frame. Recover the pending jump or return.
        if !context.actions.is_empty() {
            self.load_spill(kind_val, kind_slot)?;
        }
        let action_labels = context
            .actions
            .iter()
            .map(|_| self.ir.label())
            .collect::<Vec<_>>();
        for (index, &label) in action_labels.iter().enumerate() {
            self.number(tag, (index + 1) as f64)?;
            self.ir.branch(Opcode::JStrictEq, &[kind_val, tag], label);
        }
        self.ir.jump(end);

        self.ir.bind(on_throw);
        self.async_iterator_close(close_iter, Some(sync_s), true, statement.span.start)?;
        let rethrow = self.alloc()?;
        self.load_spill(rethrow, value_slot)?;
        self.emit(Opcode::Throw, &[rethrow]);

        for (action, label) in context.actions.into_iter().zip(action_labels) {
            self.ir.bind(label);
            let sv = self.alloc()?;
            self.load_spill(sv, value_slot)?;
            self.abrupt(action, Some(sv))?;
        }

        self.ir.bind(end);
        self.release(mark);
        self.release_spill(spill_mark);
        Ok(())
    }

    fn open_async_iterator(&mut self, iterable: u8) -> Result<(u8, u8, u8, u8)> {
        let iterator = self.alloc()?;
        let next = self.alloc()?;
        let done = self.alloc()?;
        let from_sync = self.alloc()?;

        let mark = self.mark();
        let undef = self.alloc()?;
        let null = self.alloc()?;
        self.emit(Opcode::LoadUndef, &[undef]);
        self.emit(Opcode::LoadNull, &[null]);

        let sym = self.alloc()?;
        self.get_global_prop(sym, "Symbol")?;
        let sym_ai = self.alloc()?;
        self.get_id(sym_ai, sym, "asyncIterator")?;
        let method = self.alloc()?;
        self.emit(Opcode::GetByVal, &[method, iterable, sym_ai]);

        let try_sync = self.ir.label();
        let have_method = self.ir.label();
        self.ir.branch(Opcode::JStrictEq, &[method, undef], try_sync);
        self.ir.branch(Opcode::JStrictEq, &[method, null], try_sync);
        self.emit(Opcode::LoadFalse, &[from_sync]);
        self.ir.jump(have_method);

        self.ir.bind(try_sync);
        let sym_it = self.alloc()?;
        self.get_id(sym_it, sym, "iterator")?;
        self.emit(Opcode::GetByVal, &[method, iterable, sym_it]);
        self.emit(Opcode::LoadTrue, &[from_sync]);

        self.ir.bind(have_method);
        self.call_registers(iterator, method, Some(iterable), &[])?;
        self.require_object(iterator, "Async iterator must return an object")?;
        self.get_id(next, iterator, "next")?;
        self.emit(Opcode::LoadTrue, &[done]);
        self.release(mark);
        Ok((iterator, next, done, from_sync))
    }

    /// AsyncIteratorClose. A true `sync_s` slot marks a sync iterator, which closes as
    /// %AsyncFromSyncIteratorPrototype%.return does: without a `return` method, or if it
    /// throws, the close still takes one await.
    fn async_iterator_close(
        &mut self,
        iterator: u8,
        sync_s: Option<u32>,
        suppress_errors: bool,
        span_start: u32,
    ) -> Result<()> {
        let mark = self.mark();
        let skip = self.ir.label();
        let missing = self.ir.label();

        let try_start = self.ir.label();
        let try_await = self.ir.label();
        let try_end = self.ir.label();
        let caught = self.ir.label();
        let exc = self.alloc()?;

        if suppress_errors {
            self.ir.bind(try_start);
        }
        let close_fn = self.alloc()?;
        self.get_id(close_fn, iterator, "return")?;
        let undef = self.alloc()?;
        let null = self.alloc()?;
        self.emit(Opcode::LoadUndef, &[undef]);
        self.emit(Opcode::LoadNull, &[null]);
        self.ir.branch(Opcode::JStrictEq, &[close_fn, undef], missing);
        self.ir.branch(Opcode::JStrictEq, &[close_fn, null], missing);
        let raw_closed = self.alloc()?;
        self.call_registers(raw_closed, close_fn, Some(iterator), &[])?;
        if let Some(slot) = sync_s {
            let adapt = self.mark();
            let is_async = self.ir.label();
            let is_sync = self.alloc()?;
            self.load_spill(is_sync, slot)?;
            self.ir.branch(Opcode::JFalse, &[is_sync], is_async);
            self.require_object(raw_closed, "Iterator return result is not an object")?;
            let value = self.alloc()?;
            let done = self.alloc()?;
            self.get_id(done, raw_closed, "done")?;
            self.get_id(value, raw_closed, "value")?;
            self.call_builtin(raw_closed, 572, &[value, done])?;
            self.release(adapt);
            self.ir.bind(is_async);
        }
        if suppress_errors {
            self.ir.bind(try_await);
        }
        let closed = self.alloc()?;
        self.emit_suspend_reg_mode(raw_closed, closed, span_start, true)?;
        if !suppress_errors {
            self.require_object(closed, "Iterator return result is not an object")?;
        }
        if suppress_errors {
            self.ir.bind(try_end);
            self.ir.handler(try_await, try_end, skip, exc);
        }
        self.ir.jump(skip);
        if suppress_errors {
            self.ir.bind(caught);
            self.ir.handler(try_start, try_await, caught, exc);
        }
        self.ir.bind(missing);
        if let Some(slot) = sync_s {
            let ignored = self.alloc()?;
            self.load_spill(ignored, slot)?;
            self.ir.branch(Opcode::JFalse, &[ignored], skip);
            self.emit(Opcode::LoadUndef, &[ignored]);
            self.emit_suspend_reg_mode(ignored, ignored, span_start, true)?;
        }
        self.ir.bind(skip);
        self.release(mark);
        Ok(())
    }

    /// Low-level generator suspension used by `yield*`: yields `val` and returns the raw
    /// resumed `(input, mode)` pair without immediately throwing or returning, so `yield*`
    /// can forward `.throw()` and `.return()` to the delegated inner iterator per ES2024 15.5.5.
    fn emit_yield_raw(
        &mut self,
        val: u8,
        out_input: u8,
        out_mode: u8,
        span_start: u32,
        is_async_gen: bool,
        pass_through_result: bool,
    ) -> Result<()> {
        let (outer_id, kind) = {
            let Some(r) = self.resumable.as_ref() else {
                return Err(CompileError::new("yield* outside generator"));
            };
            (r.outer_id, r.kind)
        };
        let mark = self.mark();
        let prev_span = self.ir.set_span(Some(span_start));

        let yield_val = if is_async_gen {
            let awaited = self.alloc()?;
            self.emit_suspend_reg_mode(val, awaited, span_start, true)?;
            awaited
        } else {
            val
        };

        let resume_label = self.ir.label();
        let state_num = self.resumable.as_mut().unwrap().add_resume(resume_label);
        let st = self.alloc()?;
        self.number(st, state_num as f64)?;
        self.store_synth(crate::scope::SynthId::ResumableState(outer_id), st)?;
        if pass_through_result {
            self.emit(Opcode::Ret, &[yield_val]);
        } else {
            self.emit_resumable_result(yield_val, false)?;
        }

        self.ir.bind(resume_label);
        if kind == crate::scope::ResumableKind::Generator {
            let tag = self.alloc()?;
            self.number(tag, -2.0)?;
            self.store_synth(crate::scope::SynthId::ResumableState(outer_id), tag)?;
        }
        // r0 = input, r1 = mode (0/undef = next, 1 = throw, 2 = return)
        if kind == crate::scope::ResumableKind::AsyncGenerator {
            let two = self.alloc()?;
            self.number(two, 2.0)?;
            let not_ret = self.ir.label();
            let done_unwrap = self.ir.label();
            self.ir.branch(Opcode::JStrictNeq, &[1, two], not_ret);
            // ES2024 §27.6.3.7 AsyncGeneratorUnwrapYieldResumption:
            // Await resumptionValue.[[Value]] before entering yield*'s return handler.
            self.emit(Opcode::LoadZero, &[1]);
            let awaited = self.alloc()?;
            self.emit_suspend_reg_mode(0, awaited, span_start, true)?;
            self.mov(out_input, awaited);
            self.number(out_mode, 2.0)?;
            self.ir.jump(done_unwrap);
            self.ir.bind(not_ret);
            self.mov(out_input, 0);
            self.mov(out_mode, 1);
            self.emit(Opcode::LoadZero, &[1]);
            self.ir.bind(done_unwrap);
        } else {
            self.mov(out_input, 0);
            self.mov(out_mode, 1);
            self.emit(Opcode::LoadZero, &[1]);
        }
        self.ir.set_span(prev_span);
        self.release(mark);
        Ok(())
    }

    /// Lower ES2024 `yield* expr` for both synchronous `function*` and `async function*`.
    pub(crate) fn emit_yield_star(
        &mut self,
        arg: &Expression<'a>,
        dst: u8,
        span_start: u32,
    ) -> Result<()> {
        let kind = self
            .resumable
            .as_ref()
            .map(|r| r.kind)
            .ok_or_else(|| CompileError::new("yield* outside generator"))?;
        if !matches!(
            kind,
            crate::scope::ResumableKind::Generator | crate::scope::ResumableKind::AsyncGenerator
        ) {
            return Err(CompileError::new("yield* outside generator"));
        }
        let is_async_gen = kind == crate::scope::ResumableKind::AsyncGenerator;
        let spill_mark = self.spill_mark();
        let mark = self.mark();

        let iterable = self.alloc()?;
        self.expr_into(arg, iterable)?;

        let iter_s = self.alloc_spill_slot();
        let next_s = self.alloc_spill_slot();
        let sync_s = self.alloc_spill_slot();
        let rec_val_s = self.alloc_spill_slot();
        let rec_mode_s = self.alloc_spill_slot();

        if is_async_gen {
            let (iterator, next, _done, from_sync) = self.open_async_iterator(iterable)?;
            self.store_spill(iter_s, iterator)?;
            self.store_spill(next_s, next)?;
            self.store_spill(sync_s, from_sync)?;
        } else {
            let (iterator, next, _done) = self.open_iterator(iterable)?;
            self.store_spill(iter_s, iterator)?;
            self.store_spill(next_s, next)?;
            let f_false = self.alloc()?;
            self.emit(Opcode::LoadFalse, &[f_false]);
            self.store_spill(sync_s, f_false)?;
        }

        let init_val = self.alloc()?;
        self.emit(Opcode::LoadUndef, &[init_val]);
        self.store_spill(rec_val_s, init_val)?;
        let init_mode = self.alloc()?;
        self.emit(Opcode::LoadZero, &[init_mode]);
        self.store_spill(rec_mode_s, init_mode)?;
        self.release(mark);

        let loop_head = self.ir.label();
        let do_throw = self.ir.label();
        let do_return = self.ir.label();
        let check_result = self.ir.label();
        let done_label = self.ir.label();

        // Spill slot for inner iterator result when converging from next / throw paths.
        let inner_res_s = self.alloc_spill_slot();

        self.ir.bind(loop_head);
        let step_mark = self.mark();
        let mode = self.alloc()?;
        self.load_spill(mode, rec_mode_s)?;
        let tag = self.alloc()?;
        self.number(tag, 1.0)?;
        self.ir.branch(Opcode::JStrictEq, &[mode, tag], do_throw);
        self.number(tag, 2.0)?;
        self.ir.branch(Opcode::JStrictEq, &[mode, tag], do_return);

        // Normal path: innerResult = iterator.next(received)
        {
            let cur_iter = self.alloc()?;
            let cur_next = self.alloc()?;
            let cur_val = self.alloc()?;
            self.load_spill(cur_iter, iter_s)?;
            self.load_spill(cur_next, next_s)?;
            self.load_spill(cur_val, rec_val_s)?;
            let raw_res = self.alloc()?;
            self.call_registers(raw_res, cur_next, Some(cur_iter), &[cur_val])?;
            let res = if is_async_gen {
                let awaited = self.alloc()?;
                self.emit_suspend_reg_mode(raw_res, awaited, span_start, true)?;
                awaited
            } else {
                raw_res
            };
            self.store_spill(inner_res_s, res)?;
            self.ir.jump(check_result);
        }

        // Throw path: forward .throw(received) to inner iterator
        self.ir.bind(do_throw);
        {
            let t_mark = self.mark();
            let cur_iter = self.alloc()?;
            self.load_spill(cur_iter, iter_s)?;
            let throw_fn = self.alloc()?;
            self.get_id(throw_fn, cur_iter, "throw")?;
            let undef = self.alloc()?;
            let null = self.alloc()?;
            self.emit(Opcode::LoadUndef, &[undef]);
            self.emit(Opcode::LoadNull, &[null]);
            let no_throw = self.ir.label();
            self.ir.branch(Opcode::JStrictEq, &[throw_fn, undef], no_throw);
            self.ir.branch(Opcode::JStrictEq, &[throw_fn, null], no_throw);

            let cur_val = self.alloc()?;
            self.load_spill(cur_val, rec_val_s)?;
            let raw_res = self.alloc()?;
            self.call_registers(raw_res, throw_fn, Some(cur_iter), &[cur_val])?;
            let res = if is_async_gen {
                let awaited = self.alloc()?;
                self.emit_suspend_reg_mode(raw_res, awaited, span_start, true)?;
                awaited
            } else {
                raw_res
            };
            self.store_spill(inner_res_s, res)?;
            self.ir.jump(check_result);

            // Inner iterator lacks `throw`: close it cleanly if `return` exists, then throw TypeError.
            self.ir.bind(no_throw);
            let close_iter = self.alloc()?;
            self.load_spill(close_iter, iter_s)?;
            if is_async_gen {
                self.async_iterator_close(close_iter, None, false, span_start)?;
            } else {
                let f_done = self.alloc()?;
                self.emit(Opcode::LoadFalse, &[f_done]);
                self.iterator_close(close_iter, f_done, false)?;
            }
            self.throw_error(
                "TypeError",
                "The iterator does not provide a 'throw' method",
            )?;
            self.release(t_mark);
        }

        // Return path: forward .return(received) to inner iterator
        self.ir.bind(do_return);
        {
            let r_mark = self.mark();
            let cur_iter = self.alloc()?;
            self.load_spill(cur_iter, iter_s)?;
            let ret_fn = self.alloc()?;
            self.get_id(ret_fn, cur_iter, "return")?;
            let undef = self.alloc()?;
            let null = self.alloc()?;
            self.emit(Opcode::LoadUndef, &[undef]);
            self.emit(Opcode::LoadNull, &[null]);
            let no_ret = self.ir.label();
            self.ir.branch(Opcode::JStrictEq, &[ret_fn, undef], no_ret);
            self.ir.branch(Opcode::JStrictEq, &[ret_fn, null], no_ret);

            let cur_val = self.alloc()?;
            self.load_spill(cur_val, rec_val_s)?;
            let raw_res = self.alloc()?;
            self.call_registers(raw_res, ret_fn, Some(cur_iter), &[cur_val])?;
            let res = if is_async_gen {
                let awaited = self.alloc()?;
                self.emit_suspend_reg_mode(raw_res, awaited, span_start, true)?;
                awaited
            } else {
                raw_res
            };
            self.require_object(res, "Iterator result is not an object")?;
            let is_done = self.alloc()?;
            self.get_id(is_done, res, "done")?;
            let ret_not_done = self.ir.label();
            self.ir.branch(Opcode::JFalse, &[is_done], ret_not_done);
            let ret_val = self.alloc()?;
            self.get_id(ret_val, res, "value")?;
            if is_async_gen {
                let is_sync = self.alloc()?;
                self.load_spill(is_sync, sync_s)?;
                let skip_u = self.ir.label();
                self.ir.branch(Opcode::JFalse, &[is_sync], skip_u);
                let unw = self.alloc()?;
                self.emit_suspend_reg_mode(ret_val, unw, span_start, true)?;
                self.mov(ret_val, unw);
                self.ir.bind(skip_u);
            }
            self.abrupt(crate::lower::Abrupt::Return, Some(ret_val))?;

            // Inner `return()` returned `{ done: false, value }` (e.g., yield inside inner finally):
            // yield that result and continue delegating!
            self.ir.bind(ret_not_done);
            let next_in = self.alloc()?;
            let next_mode = self.alloc()?;
            if is_async_gen {
                let y_val = self.alloc()?;
                self.get_id(y_val, res, "value")?;
                let is_sync = self.alloc()?;
                self.load_spill(is_sync, sync_s)?;
                let skip_u = self.ir.label();
                self.ir.branch(Opcode::JFalse, &[is_sync], skip_u);
                let unw = self.alloc()?;
                self.emit_suspend_reg_mode(y_val, unw, span_start, true)?;
                self.mov(y_val, unw);
                self.ir.bind(skip_u);
                self.emit_yield_raw(y_val, next_in, next_mode, span_start, false, false)?;
            } else {
                self.emit_yield_raw(res, next_in, next_mode, span_start, false, true)?;
            }
            self.store_spill(rec_val_s, next_in)?;
            self.store_spill(rec_mode_s, next_mode)?;
            self.ir.jump(loop_head);

            self.ir.bind(no_ret);
            let cur_val2 = self.alloc()?;
            self.load_spill(cur_val2, rec_val_s)?;
            let final_ret = if is_async_gen {
                let awaited = self.alloc()?;
                self.emit_suspend_reg_mode(cur_val2, awaited, span_start, true)?;
                awaited
            } else {
                cur_val2
            };
            self.abrupt(crate::lower::Abrupt::Return, Some(final_ret))?;
            self.release(r_mark);
        }

        // Common check for next / throw inner result
        self.ir.bind(check_result);
        {
            let c_mark = self.mark();
            let res = self.alloc()?;
            self.load_spill(res, inner_res_s)?;
            self.require_object(res, "Iterator result is not an object")?;
            let is_done = self.alloc()?;
            self.get_id(is_done, res, "done")?;
            let not_done = self.ir.label();
            self.ir.branch(Opcode::JFalse, &[is_done], not_done);
            self.get_id(dst, res, "value")?;
            if is_async_gen {
                let is_sync = self.alloc()?;
                self.load_spill(is_sync, sync_s)?;
                let skip_u = self.ir.label();
                self.ir.branch(Opcode::JFalse, &[is_sync], skip_u);
                let unw = self.alloc()?;
                self.emit_suspend_reg_mode(dst, unw, span_start, true)?;
                self.mov(dst, unw);
                self.ir.bind(skip_u);
            }
            self.ir.jump(done_label);

            self.ir.bind(not_done);
            let next_in = self.alloc()?;
            let next_mode = self.alloc()?;
            if is_async_gen {
                let y_val = self.alloc()?;
                self.get_id(y_val, res, "value")?;
                let is_sync = self.alloc()?;
                self.load_spill(is_sync, sync_s)?;
                let skip_u = self.ir.label();
                self.ir.branch(Opcode::JFalse, &[is_sync], skip_u);
                let t_start = self.ir.label();
                let t_end = self.ir.label();
                let t_catch = self.ir.label();
                let t_exc = self.alloc()?;
                self.ir.bind(t_start);
                let unw = self.alloc()?;
                self.emit_suspend_reg_mode(y_val, unw, span_start, true)?;
                self.mov(y_val, unw);
                self.ir.bind(t_end);
                self.ir.jump(skip_u);
                self.ir.bind(t_catch);
                self.ir.handler(t_start, t_end, t_catch, t_exc);
                let exc_slot = self.spill(t_exc)?;
                let ci = self.alloc()?;
                self.load_spill(ci, iter_s)?;
                self.async_iterator_close(ci, None, true, span_start)?;
                let rethrow = self.alloc()?;
                self.load_spill(rethrow, exc_slot)?;
                self.emit(Opcode::Throw, &[rethrow]);
                self.ir.bind(skip_u);
                self.emit_yield_raw(y_val, next_in, next_mode, span_start, false, false)?;
            } else {
                self.emit_yield_raw(res, next_in, next_mode, span_start, false, true)?;
            }
            self.store_spill(rec_val_s, next_in)?;
            self.store_spill(rec_mode_s, next_mode)?;
            self.ir.jump(loop_head);
            self.release(c_mark);
        }

        self.ir.bind(done_label);
        self.release(step_mark);
        self.release_spill(spill_mark);
        Ok(())
    }

    // @ref LLP 0005.003#step-1--reverse-pipeline-direct-lowering-green-at-every-step — ordinary returns share AsyncRun's synchronous completion inside the rejection handler.
    // @ref LLP 0007.021#2.5 — the result is always a new promise, also for `return promise`.
    pub(crate) fn complete_async_return(&mut self, value: u8) -> Result<()> {
        let result = self.alloc()?;
        self.call_builtin(result, 572, &[value])?;
        self.emit(Opcode::Ret, &[result]);
        Ok(())
    }

    /// Compile the shared `async` Promise driver helpers (`AsyncRun`, `AsyncExecutor`, `AsyncStep`, `AsyncFulfilled`, `AsyncRejected`).
    pub(crate) fn compile_async_helper(&mut self, unit: Unit<'a>) -> Result<()> {
        let helpers = self.analysis.async_helpers.unwrap();
        match unit {
            Unit::AsyncRun => {
                // Run the first step before constructing the executor. The driver
                // stores -1 on completion and a positive state on suspension.
                let try_start = self.ir.label();
                let try_end = self.ir.label();
                let caught = self.ir.label();
                let not_done = self.ir.label();
                let exc = self.alloc()?;
                let undef = self.alloc()?;
                let zero = self.alloc()?;
                self.emit(Opcode::LoadUndef, &[undef]);
                self.emit(Opcode::LoadZero, &[zero]);

                let state_cell = self.alloc()?;
                self.emit(Opcode::GetUpval, &[state_cell, 0]);
                self.ir.bind(try_start);
                let val = self.alloc()?;
                self.emit(Opcode::Call2, &[val, 0, undef, zero]);
                let state = self.alloc()?;
                self.emit(Opcode::LoadCell, &[state, state_cell]);
                self.ir.branch(Opcode::JStrictNeqI8, &[state, COMPLETED as u8], not_done);
                let after_value = self.mark();
                self.complete_async_return(val)?;
                self.ir.bind(try_end);

                self.ir.bind(not_done);
                // Only a suspension needs callbacks for subsequent steps.
                self.release(after_value);
                let base = self.alloc_n(3)?;
                let executor = base + 2;
                let [a, b] = (self.fn_base + helpers.executor).to_le_bytes();
                self.emit(Opcode::NewClosure, &[executor, a, b, 3]);
                self.emit(Opcode::SetClosureUpval, &[executor, 0, 0]);
                self.emit(Opcode::SetClosureUpval, &[executor, 1, state_cell]);
                self.emit(Opcode::SetClosureUpval, &[executor, 2, val]);
                self.get_global_prop(base, "Promise")?;
                self.emit(Opcode::LoadUndef, &[base + 1]);
                let res_pend = self.alloc()?;
                self.emit(Opcode::Construct, &[res_pend, base, 1]);
                self.emit(Opcode::Ret, &[res_pend]);

                self.ir.bind(caught);
                self.ir.handler(try_start, try_end, caught, exc);
                self.release(after_value);
                let p_ctor2 = self.alloc()?;
                self.get_global_prop(p_ctor2, "Promise")?;
                let rej_fn = self.alloc()?;
                self.get_id(rej_fn, p_ctor2, "reject")?;
                let res_rej = self.alloc()?;
                self.emit(Opcode::CallThis1, &[res_rej, rej_fn, p_ctor2, exc]);
                self.emit(Opcode::Ret, &[res_rej]);
            }
            Unit::AsyncExecutor => {
                // fn(resolve: r0, reject: r1), captures [driver, state_cell, first_val]
                let driver = self.alloc()?;
                let state_cell = self.alloc()?;
                let first_val = self.alloc()?;
                self.emit(Opcode::GetUpval, &[driver, 0]);
                self.emit(Opcode::GetUpval, &[state_cell, 1]);
                self.emit(Opcode::GetUpval, &[first_val, 2]);

                let fulfilled = self.alloc()?;
                let [a, b] = (self.fn_base + helpers.step).to_le_bytes();
                self.emit(Opcode::NewClosure, &[fulfilled, a, b, 6]);
                self.emit(Opcode::SetClosureUpval, &[fulfilled, 0, driver]);
                // Initialize the cell before the self capture publishes the closure.
                self.emit(Opcode::SetClosureUpval, &[fulfilled, 5, state_cell]);
                self.emit(Opcode::SetClosureUpval, &[fulfilled, 1, fulfilled]);
                self.emit(Opcode::SetClosureUpval, &[fulfilled, 3, 0]); // resolve
                self.emit(Opcode::SetClosureUpval, &[fulfilled, 4, 1]); // reject

                let rejected = self.alloc()?;
                let [ra, rb] = (self.fn_base + helpers.rejected).to_le_bytes();
                self.emit(Opcode::NewClosure1, &[rejected, ra, rb, fulfilled]);
                self.emit(Opcode::SetClosureUpval, &[fulfilled, 2, rejected]);

                let ign = self.alloc()?;
                let exc = self.alloc()?;
                let await_start = self.ir.label();
                let await_end = self.ir.label();
                let caught = self.ir.label();
                self.ir.bind(await_start);
                self.call_builtin(ign, 572, &[first_val, fulfilled, rejected])?;
                self.emit(Opcode::RetUndef, &[]);
                self.ir.bind(await_end);
                // The body can catch an error from reading `constructor` of the awaited promise.
                self.ir.bind(caught);
                self.ir.handler(await_start, await_end, caught, exc);
                self.emit(Opcode::Call1, &[ign, rejected, exc]);
                self.emit(Opcode::RetUndef, &[]);
            }
            Unit::AsyncStep => {
                // fn(val: r0, mode?: r1), upvals: 0=driver, 1=fulfilled(self), 2=rejected, 3=resolve, 4=reject, 5=state_cell
                // Invoked directly as onFulfilled(val) (argc=1 -> r1=undefined -> mode=0) or by
                // AsyncRejected(e) as step(e, 1) (r1=1 -> mode=1), eliminating an entire wrapper
                // closure + JS call frame on every awaited microtask!
                let driver = self.alloc()?;
                let fulfilled = self.alloc()?;
                let rejected = self.alloc()?;
                let resolve = self.alloc()?;
                let reject = self.alloc()?;
                let state_cell = self.alloc()?;
                self.emit(Opcode::GetUpval, &[driver, 0]);
                self.emit(Opcode::GetUpval, &[fulfilled, 1]);
                self.emit(Opcode::GetUpval, &[rejected, 2]);
                self.emit(Opcode::GetUpval, &[resolve, 3]);
                self.emit(Opcode::GetUpval, &[reject, 4]);
                self.emit(Opcode::GetUpval, &[state_cell, 5]);

                let has_mode = self.ir.label();
                self.ir.branch(Opcode::JStrictEqI8, &[1, 1], has_mode);
                self.emit(Opcode::LoadZero, &[1]);
                self.ir.bind(has_mode);

                let try_start = self.ir.label();
                let try_end = self.ir.label();
                let caught = self.ir.label();
                let not_done = self.ir.label();
                let await_start = self.ir.label();
                let await_end = self.ir.label();
                let await_caught = self.ir.label();
                let exc = self.alloc()?;

                self.ir.bind(try_start);
                // Keep the driver in capture zero for stack reconstruction.
                // Its register precedes the callbacks and is dead after the call.
                let val = driver;
                self.emit(Opcode::Call2, &[val, driver, 0, 1]);
                let state = self.alloc()?;
                self.emit(Opcode::LoadCell, &[state, state_cell]);
                self.ir.branch(Opcode::JStrictNeqI8, &[state, COMPLETED as u8], not_done);
                let ign = self.alloc()?;
                self.emit(Opcode::Call1, &[ign, resolve, val]);
                self.emit(Opcode::RetUndef, &[]);

                self.ir.bind(not_done);
                self.ir.bind(await_start);
                self.call_builtin(ign, 572, &[val, fulfilled, rejected])?;
                self.emit(Opcode::RetUndef, &[]);
                self.ir.bind(await_end);
                // The body can catch an error from reading `constructor` of the awaited promise.
                self.ir.bind(await_caught);
                self.ir.handler(await_start, await_end, await_caught, exc);
                self.mov(0, exc);
                self.emit(Opcode::LoadOne, &[1]);
                self.emit(Opcode::GetUpval, &[driver, 0]);
                self.ir.jump(try_start);
                self.ir.bind(try_end);

                self.ir.bind(caught);
                self.ir.handler(try_start, try_end, caught, exc);
                self.emit(Opcode::Call1, &[ign, reject, exc]);
                self.emit(Opcode::RetUndef, &[]);
            }
            Unit::AsyncFulfilled | Unit::AsyncRejected => {
                // Both kinds of step take (value, mode). The fulfilled path
                // normally invokes the step directly with mode omitted.
                let step = self.alloc()?;
                self.emit(Opcode::GetUpval, &[step, 0]);
                let mode = self.alloc()?;
                if matches!(unit, Unit::AsyncFulfilled) {
                    self.emit(Opcode::LoadZero, &[mode]);
                } else {
                    self.number(mode, 1.0)?;
                }
                let ign = self.alloc()?;
                self.emit(Opcode::Call2, &[ign, step, 0, mode]);
                self.emit(Opcode::RetUndef, &[]);
            }
            _ => unreachable!(),
        }
        Ok(())
    }
}
