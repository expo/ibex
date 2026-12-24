//! Stack capture for errors, `Error.captureStackTrace` and `util.getCallSites`.

use super::{alloc_str_val, set_prop, throw_io};
use ibex_value::Value;
use ibex_vm::Vm;
use ibex_vm::array::{array_get, array_len};
use ibex_vm::inspect_hooks::RawFrame;
use ibex_vm::object::alloc_object_with_proto;

// @ref LLP 0019.003#3-built-in-identity-and-discovery — resolve the caller in its original source file.
#[cfg(feature = "builder")]
pub(super) type ExpressionFinder = for<'a> fn(&'a str, &str, u32, u32) -> Option<&'a str>;

// @ref LLP 0019.003#63-script-contexts — a suspended caller can live
// on another thread. Resolve metadata there, without passing VM values.
pub(super) struct Site {
    frame: ibex_vm::inspect_hooks::ResolvedFrame,
    source_url: Option<String>,
    expression: Option<String>,
    construct: bool,
    toplevel: bool,
}

pub(super) fn capture(
    vm: &Vm,
    span: std::ops::Range<usize>,
    count: usize,
    #[cfg(feature = "builder")] expression: Option<ExpressionFinder>,
) -> Vec<Site> {
    let mut frames = Vec::new();
    vm.capture_raw_stack(&mut frames);
    let top = vm.live_stack_depth();
    let frames = frames.into_iter().rev().enumerate()
        .map(|(depth, raw)| (top - depth - 1, raw))
        .take_while(|&(index, _)| index >= span.start)
        .filter(|&(index, _)| index < span.end)
        .map(|(index, raw)| {
            let (construct, toplevel) = flags(vm, index);
            Saved { raw, construct, toplevel, #[cfg(feature = "builder")] index: Some(index) }
        });
    resolve(vm, frames, count, #[cfg(feature = "builder")] expression)
}

/// One frame's position. It stays valid because the host never unloads a module.
struct Saved {
    raw: RawFrame,
    construct: bool,
    toplevel: bool,
    /// The live frame, which a callback from another context can precede.
    #[cfg(feature = "builder")]
    index: Option<usize>,
}

fn flags(vm: &Vm, index: usize) -> (bool, bool) {
    let receiver = vm.roots.frames[index].this_val;
    let toplevel = receiver.is_undefined() || receiver.is_null()
        || receiver.as_ptr() == Some(vm.roots.intrinsics.global_obj);
    (ibex_vm::stack_trace::is_constructor_frame(vm, index), toplevel)
}

/// Save the positions below `end` that [`resolve`] needs for `count` sites, two
/// numbers each after the count. Most errors are never printed, so leave the
/// names, files and lines until someone reads the stack. Return nothing when
/// another context's frames may be interleaved, since those can't be looked up later.
///
/// @ref LLP 0019.003#3-built-in-identity-and-discovery — save positions, not text
fn save(vm: &Vm, end: usize, count: usize) -> Option<Vec<f64>> {
    #[cfg(feature = "builder")]
    let contexts = super::native_state::NativeState::get(vm).map(|s| &s.contexts);
    #[cfg(feature = "builder")]
    if contexts.is_some_and(|c| c.interleaves()) {
        return None;
    }
    const PC_BITS: u32 = 27;
    let top = vm.live_stack_depth();
    let mut out = vec![count as f64];
    let (mut depth, mut sure, mut helper, mut fits) = (0, 0, false, true);
    vm.walk_raw_stack(|raw| {
        depth += 1;
        let index = top - depth;
        if index >= end {
            return depth < 256;
        }
        if sure >= count {
            return false;
        }
        let (construct, toplevel) = flags(vm, index);
        fits = raw.pc < 1 << PC_BITS && raw.fn_id < 1 << 26;
        out.push(f64::from(raw.mod_id) * 4. + f64::from(u8::from(construct)) * 2. + f64::from(u8::from(toplevel)));
        out.push(f64::from(raw.fn_id) * f64::from(1u32 << PC_BITS) + f64::from(raw.pc));
        // Only named helpers, and the wrapper that follows one, can be left out later.
        let after = std::mem::replace(&mut helper, is_helper(vm, raw));
        #[cfg(feature = "builder")]
        let bridge = contexts.is_some_and(|c| c.is_shim(raw.mod_id));
        #[cfg(not(feature = "builder"))]
        let bridge = false;
        sure += usize::from(!helper && !after && !bridge);
        fits && depth < 256
    });
    fits.then_some(out)
}

fn is_helper(vm: &Vm, raw: RawFrame) -> bool {
    let module = &vm.modules[raw.mod_id as usize];
    let Some(meta) = module.func_metas.get(raw.fn_id as usize) else { return true };
    module.view().string_entry(meta.name_str)
        .is_some_and(|name| name.raw.first() == Some(&b'<') && name.raw != b"<arrow>")
}

/// Undo [`save`]. The numbers only come from there, but check them anyway.
fn restore(vm: &Vm, saved: &[f64]) -> Vec<Site> {
    let frames = saved.get(1..).unwrap_or_default().as_chunks::<2>().0.iter().map(|&[a, b]| {
        let (a, b) = (a as u64, b as u64);
        let raw = RawFrame { mod_id: (a >> 2) as u32, fn_id: (b >> 27) as u32, pc: b as u32 & ((1 << 27) - 1) };
        Saved { raw, construct: a & 2 != 0, toplevel: a & 1 != 0, #[cfg(feature = "builder")] index: None }
    }).filter(|s| (s.raw.mod_id as usize) < vm.modules.len());
    let count = saved.first().map_or(0, |&n| n as usize);
    resolve(vm, frames, count, #[cfg(feature = "builder")] None)
}

fn resolve(
    vm: &Vm,
    frames: impl Iterator<Item = Saved>,
    count: usize,
    #[cfg(feature = "builder")] mut expression: Option<ExpressionFinder>,
) -> Vec<Site> {
    let mut sites = Vec::new();
    let mut wrapper = None;
    #[cfg(feature = "builder")]
    let contexts = super::native_state::NativeState::get(vm).map(|s| &s.contexts);
    for Saved { raw, construct, toplevel, #[cfg(feature = "builder")] index } in frames {
        if sites.len() >= count {
            break;
        }
        #[cfg(feature = "builder")]
        if let (Some(state), Some(index)) = (contexts, index) {
            state.append_callback(index + 1, &mut sites, count);
            if sites.len() >= count {
                break;
            }
        }
        if wrapper.take() == Some(raw.mod_id) {
            continue;
        }
        let mut frame = vm.resolve_frame(raw);
        // @ref LLP 0019.003#3-built-in-identity-and-discovery — these
        // resumable helpers have no source span. They must not consume
        // a stackTraceLimit slot or reach user source map consumers.
        if frame.line == 0 {
            match frame.fn_name.as_str() {
                // On first entry the driver has already supplied this
                // function's position. The caller of AsyncRun is its
                // wrapper. Resumed continuations have no such caller.
                "<async_run>" => {
                    wrapper = Some(raw.mod_id);
                    continue;
                }
                "<async_step>" | "<async_executor>" | "<async_fulfilled>"
                | "<async_rejected>" | "<async_gen_run>" | "<async_gen_executor>"
                | "<async_gen_step>" | "<mod_run_dep>" | "<mod_import_lazy>"
                | "<mod_resolve_ns>" | "<ibex-module-graph>" => continue,
                _ => {}
            }
        }
        #[cfg(feature = "builder")]
        if contexts.is_some_and(|state| state.is_bridge(raw.mod_id, &frame.fn_name)) {
            continue;
        }
        if let Some(file) = vm.modules[raw.mod_id as usize].view().debug_func_source_file(raw.fn_id) {
            frame.source_file = file;
        }
        #[cfg(feature = "builder")]
        let source_url = contexts.and_then(|c| c.filenames.get(&raw.mod_id))
            .map(|file| std::mem::replace(&mut frame.source_file, file.clone()));
        // @ref LLP 0019.003#33-assertions — only the first application
        // call can supply the text of a failed assertion.
        #[cfg(feature = "builder")]
        let text = if frame.source_file.is_empty() {
            None
        } else {
            expression.take().and_then(|find| {
                let text = vm.frame_source(raw)?;
                find(text, &frame.source_file, frame.line, frame.col).map(str::to_owned)
            })
        };
        #[cfg(not(feature = "builder"))]
        let (source_url, text) = (None, None);
        sites.push(Site { frame, source_url, expression: text, construct, toplevel });
    }
    sites
}

pub(super) fn call_sites(
    vm: &mut Vm,
    count: usize,
    skip: Option<Value>,
    structured: bool,
    #[cfg(feature = "builder")] expression: Option<ExpressionFinder>,
) -> Result<Value, Value> {
    use ibex_heap::ElementsKind;
    use ibex_vm::array::{alloc_array, array_push};

    // Compare closures before allocating. The default skip omits the
    // getCallSites or captureStackTrace wrapper.
    let live = &vm.roots.frames[..vm.live_stack_depth()];
    let end = match skip {
        None => Some(live.len().saturating_sub(1)),
        Some(ctor) => live.iter().rposition(|f| f.closure == ctor),
    };
    if structured && let Some(saved) = save(vm, end.unwrap_or(0), count) {
        // One allocation holds every number, so nothing can move in between.
        let arr = alloc_array(vm, saved.len(), ElementsKind::PackedDouble)
            .map_err(|_| throw_io(vm, "Cannot allocate a stack"))?;
        for n in saved {
            array_push(vm, arr, Value::from_f64(n))
                .map_err(|_| throw_io(vm, "Cannot store a stack"))?;
        }
        return Ok(Value::from_object(arr));
    }
    #[cfg(feature = "builder")]
    let sites = end.map_or_else(Vec::new, |end| {
        super::script_context::capture_stack(vm, end, count, expression)
    });
    #[cfg(not(feature = "builder"))]
    let sites = capture(vm, 0..end.unwrap_or(0), count);
    records(vm, sites, structured)
}

/// The records behind a stack that `call_sites` saved as numbers.
pub(super) fn saved_sites(vm: &mut Vm, saved: Value) -> Result<Value, Value> {
    let ptr = saved.as_ptr().unwrap();
    // SAFETY: the caller passed a live object, and this only reads its header.
    let header = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const ibex_heap::CellHeader) };
    if header.kind() != Some(ibex_heap::CellKind::Array) {
        return Err(throw_io(vm, "Invalid saved stack"));
    }
    let numbers: Vec<f64> = (0..array_len(vm, ptr))
        .map(|i| array_get(vm, ptr, i).as_f64().unwrap_or(0.)).collect();
    let sites = restore(vm, &numbers);
    records(vm, sites, true)
}

fn records(vm: &mut Vm, sites: Vec<Site>, structured: bool) -> Result<Value, Value> {
    use ibex_heap::ElementsKind;
    use ibex_value::HeapPtr32;
    use ibex_vm::array::{alloc_array, array_push};

    let arr = alloc_array(vm, sites.len(), ElementsKind::PackedValues)
        .map_err(|_| throw_io(vm, "Cannot allocate call sites"))?;
    let root = vm.push_root(Value::from_object(arr));
    let result = (|| {
        for Site {frame, source_url, expression, construct, toplevel} in sites {
            let obj = alloc_object_with_proto(vm, HeapPtr32::NULL, 6)
                .map_err(|_| throw_io(vm, "Cannot allocate call site"))?;
            let site = vm.push_root(Value::from_object(obj));
            if structured {
                if let Some(url) = source_url {
                    let url = alloc_str_val(vm, &url)?;
                    set_prop(vm, site, "sourceURL", url)?;
                }
                set_prop(vm, site, "construct", Value::from_bool(construct))?;
                set_prop(vm, site, "toplevel", Value::from_bool(toplevel))?;
            }
            if let Some(text) = expression {
                let value = alloc_str_val(vm, &text)?;
                set_prop(vm, site, "expression", value)?;
            }
            let name = match frame.fn_name.as_str() {
                "<module>" | "<anonymous>" | "<ibex-module-graph>" => "",
                name => name,
            };
            let id = frame.mod_id.to_string();
            for (key, val) in [
                ("functionName", name),
                ("scriptId", &id),
                ("scriptName", &frame.source_file),
            ] {
                let string = alloc_str_val(vm, val)?;
                set_prop(vm, site, key, string)?;
            }
            for (key, n) in [
                ("lineNumber", frame.line),
                ("columnNumber", frame.col),
                ("column", frame.col),
            ] {
                set_prop(vm, site, key, Value::from_f64(n as f64))?;
            }
            let ptr = vm.root_at(root).as_ptr().unwrap();
            array_push(vm, ptr, vm.root_at(site))
                .map_err(|_| throw_io(vm, "Cannot store call site"))?;
            vm.pop_roots(site);
        }
        Ok(vm.root_at(root))
    })();
    vm.pop_roots(root);
    result
}
