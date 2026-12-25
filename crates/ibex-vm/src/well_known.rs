//! Property names that the VM reads on hot paths.
use crate::string::AtomTable;

/// Pre-interned common property atoms for O(1) builtin and VM access.
#[derive(Copy, Clone, Debug, Default)]
pub struct WellKnownAtoms {
    pub length: u32,
    pub prototype: u32,
    pub constructor: u32,
    pub name: u32,
    pub message: u32,
    pub stack: u32,
    pub to_string: u32,
    pub value_of: u32,
    pub byte_length: u32,
    pub byte_offset: u32,
    pub buffer: u32,
    pub proto_key: u32,
    pub enumerable: u32,
    pub configurable: u32,
    pub value: u32,
    pub writable: u32,
    pub get: u32,
    pub set: u32,
    pub then: u32,
    pub next: u32,
    pub done: u32,
    pub return_: u32,
    pub date_ms: u32,
    /// State of a `matchAll` iterator: expression, text, `global`, `unicode` and done.
    pub match_all: [u32; 5],
}

impl WellKnownAtoms {
    pub fn intern_all(atoms: &mut AtomTable) -> Self {
        Self {
            length: atoms.intern("length"),
            prototype: atoms.intern("prototype"),
            constructor: atoms.intern("constructor"),
            name: atoms.intern("name"),
            message: atoms.intern("message"),
            stack: atoms.intern("stack"),
            to_string: atoms.intern("toString"),
            value_of: atoms.intern("valueOf"),
            byte_length: atoms.intern("byteLength"),
            byte_offset: atoms.intern("byteOffset"),
            buffer: atoms.intern("buffer"),
            proto_key: atoms.intern("__proto__"),
            enumerable: atoms.intern("enumerable"),
            configurable: atoms.intern("configurable"),
            value: atoms.intern("value"),
            writable: atoms.intern("writable"),
            get: atoms.intern("get"),
            set: atoms.intern("set"),
            then: atoms.intern("then"),
            next: atoms.intern("next"),
            done: atoms.intern("done"),
            return_: atoms.intern("return"),
            date_ms: atoms.intern_internal("\0@date_ms"),
            match_all: ["\0@ma_re", "\0@ma_str", "\0@ma_global", "\0@ma_unicode", "\0@ma_done"]
                .map(|name| atoms.intern_internal(name)),
        }
    }
}
