import { certify, requires, type i32 } from "@ibex/prelude";

// True defect: dynamic-length heap allocation inside a `certify("no-alloc")` function.
export function allocInsideNoAlloc(n: i32): i32 {
    certify("no-alloc", "no-trap", "terminates");
    requires(n >= 1 && n <= 1024);
    const tmp = new Uint8Array(n);
    return tmp.length;
}
