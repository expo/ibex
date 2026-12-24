//! Zero-hot-path-overhead `Error.prototype.stack` capture, `Error.captureStackTrace`,
//! and `Error.prototype.toString`.
//!
//! Stack traces are materialized strictly on error construction by walking the active
//! `Vm` call-frame stack (`frames_base..=fp`) and resolving each frame's `(fn_id, pc)`
//! through the optional `.ibc` debug line table.

use crate::object;
use crate::shape::PROP_NON_ENUM;
use crate::vm::Vm;
use ibex_bc::ModuleView;
use ibex_value::{HeapPtr32, Value};

const MAX_STACK_FRAMES: usize = 64;

// @ref LLP 0019.003#3-built-in-identity-and-discovery — only an opting-in host
// installs a trusted stack collector. Keep its reference on the realm graph
// so moving GC and snapshot restore treat it like any other closure.
#[cfg(feature = "host-error-stack")]
const CAPTURE: &str = "\0@hostErrorCapture";

/// The interpreter records fast constructors on the frame and reentrant
/// constructors in the same side table used for new.target.
#[cfg(feature = "host-error-stack")]
pub fn is_constructor_frame(vm: &Vm, index: usize) -> bool {
    let frame = &vm.roots.frames[index];
    let ptr = std::ptr::from_ref(frame) as usize;
    frame.is_construct() || vm.construct_targets.iter().any(|&(fp, _)| fp == ptr)
}

#[cfg(feature = "host-error-stack")]
pub fn install_error_capture(vm: &mut Vm, capture: Value) -> Result<(), crate::VmError> {
    let atom = vm.roots.atoms.intern_internal(CAPTURE);
    object::put_own_prop_with_attrs(vm, vm.roots.intrinsics.error_proto, atom, capture, 0)
        .map_err(|_| crate::VmError::OutOfMemory)
}

/// Only ordinary JS constructors take this path. VM exceptions, including
/// allocation failures, must never reenter JS while constructing a diagnostic.
#[cfg(feature = "host-error-stack")]
pub(crate) fn capture_error(vm: &mut Vm, target: Value) -> Result<bool, Value> {
    let Some(atom) = vm.roots.atoms.lookup_internal(CAPTURE) else {
        return Ok(false);
    };
    let proto = Value::from_object(vm.roots.intrinsics.error_proto);
    let capture = object::get_prop_by_atom(vm, proto, atom);
    if capture.is_undefined() {
        return Ok(false);
    }
    // @ref LLP 0019.003#3-built-in-identity-and-discovery — super()
    // reserves new.target for the next JS frame. The native Error
    // constructor has no frame of its own. Hide the chain through the
    // original constructor only while that reservation is still pending.
    let skip = vm.construct_targets.last()
        .filter(|&&(fp, _)| fp == vm.state.fp.wrapping_add(1) as usize)
        .map_or(Value::UNDEFINED, |&(_, root)| vm.root_at(root));
    vm.call_value(capture, Value::UNDEFINED, &[target, skip])?;
    Ok(true)
}

/// Where compact AOT code is, innermost first: the frame that entered it and the position of each
/// function, counted in bytes of code from the first function of the module.
/// @ref LLP 0024#245-stack-traces — `LN_MARK` in `lean.h` writes these between the root slots
fn compact_frames(vm: &Vm) -> Vec<(usize, Vec<u32>)> {
    let used = (vm.state.lean_sp as usize - vm.state.lean_base as usize) / size_of::<u32>();
    let mut found = Vec::new();
    let mut positions = Vec::new();
    for slot in vm.roots.lean_roots[..used].iter().rev().filter(|&&slot| slot & 7 == 7 && slot >> 3 >= 32) {
        let mark = (slot >> 3) - 32;
        if mark & 1 == 0 {
            positions.push(mark >> 1);
        } else {
            found.push(((mark >> 1) as usize, std::mem::take(&mut positions)));
        }
    }
    found
}

/// The function and the offset in its code at a position of [`compact_frames`].
fn compact_position(module: &crate::vm::LoadedModule, mut at: u32) -> Option<(u32, Option<u32>)> {
    for (id, meta) in module.func_metas.iter().enumerate() {
        if at < meta.code_len { return Some((id as u32, Some(at))); }
        at -= meta.code_len;
    }
    None
}

/// Format a V8-compatible stack trace string from the currently active `Vm` frame stack.
/// Never allocates on the GC heap or triggers GC.
pub fn format_stack_trace(
    vm: &Vm,
    name: &str,
    msg: &str,
    skip_until_closure: Option<Value>,
) -> String {
    let mut out = if msg.is_empty() {
        name.to_owned()
    } else {
        format!("{name}: {msg}")
    };

    if vm.roots.active_frames == 0
        || vm.state.fp.is_null()
        || vm.state.frames_base.is_null()
        || vm.state.fp < vm.state.frames_base
        || vm.state.fp >= vm.state.frames_end
    {
        return out;
    }

    if vm.modules.is_empty() {
        return out;
    }

    let mut cur_fp = vm.state.fp;
    let mut frame_ip = vm.state.cur_ip;
    let mut is_innermost = true;
    let mut skipping = skip_until_closure.is_some();
    let mut emitted = 0usize;
    let mut cached_views: Vec<(usize, ModuleView<'_>)> = Vec::new();
    let mut compact = compact_frames(vm).into_iter().peekable();
    // Compact code does not keep the closure of a frame, so any closure of the function ends the skipping.
    let skipped_fn = skip_until_closure.and_then(|v| v.as_ptr()).and_then(|p| {
        let hdr = unsafe { *vm.heap.ptr_to_raw(p).cast::<ibex_heap::CellHeader>() };
        (hdr.kind() == Some(ibex_heap::CellKind::Closure)).then_some(hdr.extra)
    });

    'frames: loop {
        let frame = unsafe { &*cur_fp };
        let caller_saved_ip = frame.saved_ip;
        let f_mod = frame.module_id() as usize;
        let mod_id = if f_mod < vm.modules.len() {
            f_mod
        } else {
            vm.active_module as usize
        };
        let Some(module) = vm.modules.get(mod_id) else {
            break;
        };
        let depth = (cur_fp as usize - vm.state.frames_base as usize) / size_of::<crate::abi::CallFrame>();
        let positions = compact.next_if(|&(entry, _)| entry == depth).map_or_else(Vec::new, |(_, positions)| positions);
        let is_compact = !positions.is_empty();
        // An array builtin roots its values in a copy of the frame that entered compact code.
        let holder = compact.peek().is_some_and(|&(entry, _)| entry + 1 == depth) && unsafe { &*cur_fp.sub(1) }.closure == frame.closure;
        let framed = (!is_compact && !holder).then(|| (frame.fn_id, resolve_frame_pc(module, frame.fn_id, frame_ip, is_innermost)));

        for (fn_id, pc) in positions.iter().filter_map(|&at| compact_position(module, at)).chain(framed) {
            if skipping {
                skipping = if is_compact { Some(fn_id) != skipped_fn } else { Some(frame.closure) != skip_until_closure };
                is_innermost = false;
                continue;
            }
            let view = if let Some(idx) = cached_views.iter().position(|(id, _)| *id == mod_id) {
                &cached_views[idx].1
            } else {
                cached_views.push((mod_id, module.view()));
                &cached_views.last().unwrap().1
            };
            let source_file = view.debug_func_source_text(fn_id);
            let raw_name = module
                .func_metas
                .get(fn_id as usize)
                .and_then(|meta| view.string_text(meta.name_str))
                .unwrap_or_default();
            if matches!(
                raw_name.as_ref(),
                "<ibex-module-graph>" | "<mod_run_dep>" | "<mod_import_lazy>" | "<mod_resolve_ns>"
            ) && !is_innermost
            {
                continue;
            }
            is_innermost = false;
            let fn_name = match raw_name.as_ref() {
                "<script>" => "<module>",
                "<arrow>" | "" => {
                    if fn_id == module.entry_func && raw_name.is_empty() {
                        "<module>"
                    } else {
                        "<anonymous>"
                    }
                }
                other => other,
            };

            let loc = pc.and_then(|p| view.lookup_line(fn_id, p));

            out.push_str("\n    at ");
            out.push_str(fn_name);
            if source_file.is_some() || loc.is_some() {
                out.push_str(" (");
                out.push_str(source_file.as_deref().unwrap_or("<anonymous>"));
                if let Some((line, col)) = loc {
                    push_position(&mut out, line);
                    push_position(&mut out, col);
                }
                out.push(')');
            }

            emitted += 1;
            if emitted >= MAX_STACK_FRAMES {
                break 'frames;
            }
        }

        if cur_fp == vm.state.frames_base {
            break;
        }
        cur_fp = unsafe { cur_fp.sub(1) };
        frame_ip = caller_saved_ip;
        is_innermost = false;
    }

    out
}

/// Append `:n`. A stack has two per frame, enough for `write!` to show in profiles.
fn push_position(out: &mut String, mut n: u32) {
    let mut digits = [0u8; 10];
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    out.push(':');
    out.extend(digits[at..].iter().map(|&d| char::from(d)));
}

fn resolve_frame_pc(
    module: &crate::vm::LoadedModule,
    fn_id: u32,
    ip: *const u8,
    is_innermost: bool,
) -> Option<u32> {
    let idx = fn_id as usize;
    let fm = module.funcs.get(idx)?;
    let meta = module.func_metas.get(idx)?;
    let code_base = fm.code;
    let code_len = meta.code_len as usize;
    if code_base.is_null() || code_len == 0 {
        return None;
    }
    if ip.is_null() {
        return Some(0);
    }
    let ip_addr = ip as usize;
    let base_addr = code_base as usize;
    if ip_addr < base_addr || ip_addr > base_addr + code_len {
        return Some(0);
    }
    let raw_off = ip_addr - base_addr;
    let pc = if is_innermost {
        raw_off.min(code_len - 1)
    } else {
        raw_off.saturating_sub(1).min(code_len - 1)
    };
    Some(pc as u32)
}

/// Construct a new Error object with own `name`, `message`, and captured `stack` data properties.
pub fn make_error_with_proto(vm: &mut Vm, proto: HeapPtr32, name: &str, msg: &str) -> Value {
    let Ok(obj) = object::alloc_object_with_proto(vm, proto, 4) else {
        return Value::UNDEFINED;
    };
    let stack_str = format_stack_trace(vm, name, msg, None);
    let saved = vm.push_root(Value::from_object(obj));
    let a_err = vm.roots.atoms.intern_internal("\0@error");
    let _ = object::put_own_prop_unchecked(vm, vm.root_at(saved).as_ptr().unwrap(), a_err, Value::TRUE);
    if let Ok(ns) = vm.alloc_str(name) {
        let cur_obj = vm.root_at(saved).as_ptr().unwrap();
        let _ = object::put_own_prop_with_attrs(vm, cur_obj, vm.wk.name, Value::from_string(ns), PROP_NON_ENUM);
    }
    if let Ok(ms) = vm.alloc_str(msg) {
        let cur_obj = vm.root_at(saved).as_ptr().unwrap();
        let _ = object::put_own_prop_with_attrs(vm, cur_obj, vm.wk.message, Value::from_string(ms), PROP_NON_ENUM);
    }
    if let Ok(ss) = vm.alloc_str(&stack_str) {
        let cur_obj = vm.root_at(saved).as_ptr().unwrap();
        let _ = object::put_own_prop_with_attrs(vm, cur_obj, vm.wk.stack, Value::from_string(ss), PROP_NON_ENUM);
    }
    let res = vm.root_at(saved);
    vm.pop_roots(saved);
    res
}

/// `Error.captureStackTrace(targetObject[, constructorOpt])`
pub fn builtin_error_capture_stack_trace(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let target = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !target.is_object() {
        return Err(vm.make_type_error("Error.captureStackTrace target must be an object"));
    }
    let ctor_opt = args.get(1).copied().filter(|v| v.is_object());
    let saved = vm.push_root(target);
    let name_val = object::get_prop_by_atom(vm, vm.root_at(saved), vm.wk.name);
    let msg_val = object::get_prop_by_atom(vm, vm.root_at(saved), vm.wk.message);
    let name = if name_val.is_undefined() {
        "Error".to_owned()
    } else {
        vm.format_value(name_val)
    };
    let msg = if msg_val.is_undefined() {
        String::new()
    } else {
        vm.format_value(msg_val)
    };
    let stack_str = format_stack_trace(vm, &name, &msg, ctor_opt);
    let ss = vm
        .alloc_str(&stack_str)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    let cur_obj = vm.root_at(saved).as_ptr().unwrap();
    let _ = object::put_own_prop_with_attrs(vm, cur_obj, vm.wk.stack, Value::from_string(ss), PROP_NON_ENUM);
    vm.pop_roots(saved);
    Ok(Value::UNDEFINED)
}

/// `Error.prototype.toString()`
pub fn builtin_error_to_string(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    if !this_val.is_object() {
        return Err(vm.make_type_error("Error.prototype.toString requires an object"));
    }
    let saved = vm.push_root(this_val);
    let name_val = object::get_prop_result(vm, vm.root_at(saved), vm.wk.name, None)
        .inspect_err(|_| vm.pop_roots(saved))?;
    let name = if name_val.is_undefined() {
        "Error".to_owned()
    } else {
        crate::coerce::to_string_val(vm, name_val).inspect_err(|_| vm.pop_roots(saved))?
    };
    let msg_val = object::get_prop_result(vm, vm.root_at(saved), vm.wk.message, None)
        .inspect_err(|_| vm.pop_roots(saved))?;
    let msg = if msg_val.is_undefined() {
        String::new()
    } else {
        crate::coerce::to_string_val(vm, msg_val).inspect_err(|_| vm.pop_roots(saved))?
    };
    vm.pop_roots(saved);
    let formatted = if name.is_empty() {
        msg
    } else if msg.is_empty() {
        name
    } else {
        format!("{name}: {msg}")
    };
    let s = vm
        .alloc_str(&formatted)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    Ok(Value::from_string(s))
}

impl Vm {
    pub fn make_type_error(&mut self, msg: &str) -> Value {
        let p = self.roots.intrinsics.type_error_proto;
        self.make_error_with_proto(p, "TypeError", msg)
    }

    pub fn make_range_error(&mut self, msg: &str) -> Value {
        let p = self.roots.intrinsics.range_error_proto;
        self.make_error_with_proto(p, "RangeError", msg)
    }

    pub fn make_syntax_error(&mut self, msg: &str) -> Value {
        let p = self.roots.intrinsics.syntax_error_proto;
        self.make_error_with_proto(p, "SyntaxError", msg)
    }

    pub fn make_reference_error(&mut self, msg: &str) -> Value {
        let p = self.roots.intrinsics.reference_error_proto;
        self.make_error_with_proto(p, "ReferenceError", msg)
    }

    pub fn make_error_with_proto(&mut self, proto: HeapPtr32, name: &str, msg: &str) -> Value {
        make_error_with_proto(self, proto, name, msg)
    }
}
