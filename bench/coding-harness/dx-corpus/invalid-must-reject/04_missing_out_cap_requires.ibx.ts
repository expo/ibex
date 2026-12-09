import { certify, requires, type In, type Out, type i32 } from "@ibex/prelude";

// True defect: missing `requires(len <= out.length)` allows OOB write into `out`.
export function copyUncheckedOut(src: In<Uint8Array>, out: Out<Uint8Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= src.length);
    for (let i: i32 = 0; i < len; i++) {
        out[i] = src[i];
    }
    return len;
}
