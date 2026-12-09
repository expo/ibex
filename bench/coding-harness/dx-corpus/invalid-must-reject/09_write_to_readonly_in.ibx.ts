import { certify, requires, type In, type i32 } from "@ibex/prelude";

// True defect: mutates read-only `In<Uint8Array>` input buffer.
export function mutateReadOnlyInput(buf: In<Uint8Array>): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(buf.length >= 1);
    buf[0] = 42;
    return buf[0];
}
