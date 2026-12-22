//! Shared by test crates.

/// Generated C without the copies that finish a typed call. Each repeats the loops of its function.
pub fn without_rest(c: &str) -> String {
    let mut out = String::new();
    let mut rest = c;
    while let Some(at) = rest.find("\nIBEX_AOT_FN_LINK __attribute__((noinline)) int32_t ibex_aot_rest_") {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        rest = rest.find("\n}\n").map_or("", |end| &rest[end + 2..]);
    }
    out + rest
}
