import { certify, requires, type In, type i32 } from "@ibex/prelude";

// True defect: reads `buf[idx - 1]` when `idx === 0` (negative index -1).
export function readPrevUnsafe(buf: In<Uint8Array>, idx: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(idx >= 0 && idx < buf.length);
    return buf[idx - 1];
}
