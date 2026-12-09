import { certify, type In, type i32 } from "@ibex/prelude";

// True defect: missing `requires(len >= 0 && len <= buf.length)` allows caller to pass `len > buf.length`.
export function sumUnboundedLen(buf: In<Uint8Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    let acc: i32 = 0;
    for (let i: i32 = 0; i < len; i++) {
        acc = (acc + buf[i]) | 0;
    }
    return acc;
}
