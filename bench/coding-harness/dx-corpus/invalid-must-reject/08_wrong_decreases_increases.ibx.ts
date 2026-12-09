import { certify, invariant, decreases, requires, type In, type i32 } from "@ibex/prelude";

// True defect: invalid `decreases(i)` measure actually increases each iteration.
export function wrongDecreasesMeasure(buf: In<Uint8Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= buf.length);
    let i: i32 = 0;
    let sum: i32 = 0;
    while (i < len) {
        invariant(i >= 0 && i <= len);
        decreases(i);
        sum = (sum + buf[i]) | 0;
        i = (i + 1) | 0;
    }
    return sum;
}
