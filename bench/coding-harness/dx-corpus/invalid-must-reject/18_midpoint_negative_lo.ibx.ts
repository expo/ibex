import { certify, requires, type In, type i32 } from "@ibex/prelude";

// True defect (unsigned shift on negative lo): `((-1 + 0) >>> 1) | 0 === 2147483647` (OOB!).
export function midpointNegativeLo(arr: In<Int32Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 1 && len <= arr.length && len <= 1073741824);

    const lo: i32 = -1;
    const hi: i32 = 0;
    const mid: i32 = ((lo + hi) >>> 1) | 0;
    return arr[mid];
}
