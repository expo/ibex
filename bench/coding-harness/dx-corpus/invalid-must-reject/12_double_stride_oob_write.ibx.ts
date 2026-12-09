import { certify, requires, type Out, type i32 } from "@ibex/prelude";

// True defect: writes `out[i * 2 + 1]` while `requires` only guarantees `n <= out.length` (2x OOB!).
export function stride2TooSmallOut(out: Out<Int32Array>, n: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(n >= 0 && n <= out.length && n <= 100000);
    for (let i: i32 = 0; i < n; i++) {
        const slot: i32 = (i * 2) | 0;
        out[slot] = i;
        out[slot + 1] = i;
    }
    return n;
}
