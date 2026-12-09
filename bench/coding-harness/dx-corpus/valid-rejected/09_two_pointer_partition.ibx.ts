import { certify, invariant, decreases, requires, type InOut, type i32 } from "@ibex/prelude";

// Sound two-pointer partition around pivot.
export function partitionPivot(arr: InOut<Int32Array>, len: i32, pivot: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 1 && len <= arr.length);

    let lo: i32 = 0;
    let hi: i32 = (len - 1) | 0;
    while (lo <= hi) {
        invariant(lo >= 0 && hi >= -1 && hi < len && lo <= len);
        decreases(hi - lo + 1);
        if (arr[lo] < pivot) {
            lo = (lo + 1) | 0;
        } else {
            const tmp: i32 = arr[lo];
            arr[lo] = arr[hi];
            arr[hi] = tmp;
            hi = (hi - 1) | 0;
        }
    }
    return lo;
}
