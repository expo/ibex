//! Build a string from pieces, one byte per unit until a piece needs UTF-16.
//! @ref LLP 0007.020#2.6 — text that fits in one byte stays that way.
use crate::coerce::to_string_val;
use crate::string::{find_bytes_index_of, string_parts};
use crate::string_es2024::{append_raw_units, append_utf16_units};
use crate::vm::Vm;
use ibex_value::{HeapPtr32, Value};

pub(crate) struct TextBuilder {
    bytes: Vec<u8>,
    /// Replaces `bytes` as soon as a unit does not fit.
    units: Option<Vec<u16>>,
}

impl TextBuilder {
    pub(crate) fn with_capacity(len: usize) -> Self {
        Self { bytes: Vec::with_capacity(len), units: None }
    }

    fn widen(&mut self) -> &mut Vec<u16> {
        let bytes = &mut self.bytes;
        self.units.get_or_insert_with(|| {
            let mut units = Vec::with_capacity(bytes.capacity());
            append_raw_units(&mut units, bytes, false);
            *bytes = Vec::new();
            units
        })
    }

    /// Append units `start..end` of a string.
    pub(crate) fn push_span(&mut self, vm: &mut Vm, text: HeapPtr32, start: usize, end: usize) -> Result<(), Value> {
        if start == end {
            return Ok(());
        }
        // SAFETY: a live string, and nothing below allocates on the heap.
        let (raw, wide, _, _) = unsafe { string_parts(&vm.heap, text) };
        let width = 1 + usize::from(wide);
        let raw = &raw[start * width..end * width];
        if !wide && self.units.is_none() {
            self.bytes.extend_from_slice(raw);
        } else {
            append_raw_units(self.widen(), raw, wide);
        }
        // Guest code picks how much each piece adds. Stop before the text outgrows the heap.
        let len = self.units.as_ref().map_or(self.bytes.len(), Vec::len);
        if len > vm.heap.max_heap_bytes { Err(vm.make_range_error("oom")) } else { Ok(()) }
    }

    /// Append `ToString(value)`, which can run guest code.
    pub(crate) fn push_value(&mut self, vm: &mut Vm, value: Value) -> Result<(), Value> {
        if value.is_string() {
            let ptr = value.as_ptr().unwrap();
            let len = unsafe { string_parts(&vm.heap, ptr).2 } as usize;
            return self.push_span(vm, ptr, 0, len);
        }
        if value.is_object() || self.units.is_some() {
            return append_utf16_units(vm, value, self.widen());
        }
        let text = to_string_val(vm, value)?;
        if text.is_ascii() {
            self.bytes.extend_from_slice(text.as_bytes());
        } else {
            self.widen().extend(text.encode_utf16());
        }
        Ok(())
    }

    pub(crate) fn finish(self, vm: &mut Vm) -> Result<Value, Value> {
        let text = match self.units {
            Some(units) => crate::string_es2024::alloc_utf16_units(vm, &units)?,
            None if self.bytes.is_empty() => vm.get_empty_str().map_err(|_| vm.make_range_error("oom"))?,
            None => vm.alloc_ascii_owned(self.bytes).map_err(|_| vm.make_range_error("oom"))?,
        };
        Ok(Value::from_string(text))
    }
}

/// `replace` and `replaceAll` of a string by a function. Leaves an empty pattern, and text or a
/// pattern with UTF-16 units, to the general path.
pub(crate) fn replace_by_function(
    vm: &mut Vm,
    [subject, pattern, callback]: [Value; 3],
    all: bool,
) -> Option<Result<Value, Value>> {
    // All matches are found before the first call.
    let mut found = Vec::new();
    let (len, size) = {
        let bytes = |v: Value| {
            let ptr = v.is_string().then(|| v.as_ptr()).flatten()?;
            // SAFETY: a live string. The borrow of `vm` rules out moving it.
            let (raw, wide, _, _) = unsafe { string_parts(&vm.heap, ptr) };
            (!wide).then_some(raw)
        };
        let (text, pat) = (bytes(subject)?, bytes(pattern)?);
        if pat.is_empty() || !crate::proxy::is_callable(vm, callback) {
            return None;
        }
        let mut from = 0;
        while let Some(at) = find_bytes_index_of(text, pat, from) {
            found.push(at);
            from = at + pat.len();
            if !all {
                break;
            }
        }
        (text.len(), pat.len())
    };
    if found.is_empty() {
        return Some(Ok(subject));
    }
    let mut scope = vm.root_scope();
    let [subject, pattern, callback] = [subject, pattern, callback].map(|v| scope.root(v));
    let run = || {
        let live = scope.get(callback);
        let fast = crate::array::resolve_fast_closure(scope.vm(), live);
        let mut out = TextBuilder::with_capacity(len);
        let mut end = 0;
        for at in found {
            let text = scope.get_ptr(subject);
            out.push_span(scope.vm(), text, end, at)?;
            let args = [scope.get(pattern), Value::from_f64(at as f64), scope.get(subject)];
            let live = scope.get(callback);
            let piece = crate::array::call_iter_cb(scope.vm(), fast, live, Value::UNDEFINED, &args)?;
            out.push_value(scope.vm(), piece)?;
            end = at + size;
        }
        let text = scope.get_ptr(subject);
        out.push_span(scope.vm(), text, end, len)?;
        out.finish(scope.vm())
    };
    Some(run())
}
