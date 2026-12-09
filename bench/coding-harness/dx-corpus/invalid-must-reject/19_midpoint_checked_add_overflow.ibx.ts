import { certify, requires, type In, type i32 } from "@ibex/prelude";

// True defect (i32 checked-add overflow): `lo + hi` overflows `i32` when `len` can exceed 1073741824.
export function midpointCheckedAddOverflow(arr: In<Int32Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 2 && len <= arr.length);

    const lo: i32 = (len - 2) | 0;
    const hi: i32 = (len - 1) | 0;
    const mid: i32 = ((lo + hi) >>> 1) | 0;
    return arr[mid];
}
