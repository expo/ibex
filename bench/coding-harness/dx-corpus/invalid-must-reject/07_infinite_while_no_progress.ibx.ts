import { certify, requires, type In, type i32 } from "@ibex/prelude";

// True defect: infinite `while` loop that fails to advance `i`.
export function infiniteScan(buf: In<Uint8Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= buf.length);
    let i: i32 = 0;
    let sum: i32 = 0;
    while (i < len) {
        sum = (sum + buf[i]) | 0;
    }
    return sum;
}
