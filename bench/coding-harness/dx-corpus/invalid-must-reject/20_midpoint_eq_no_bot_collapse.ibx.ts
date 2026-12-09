import { certify, requires, type In, type i32 } from "@ibex/prelude";

// True defect (OOB at lo == hi == len): must NOT collapse DBM to bottom when lo <= hi allows equality!
export function midpointEqNoBotCollapse(arr: In<Int32Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= arr.length && len <= 1073741823);

    const lo: i32 = len;
    const hi: i32 = len;
    const mid: i32 = ((lo + hi) >>> 1) | 0;
    return arr[mid];
}
