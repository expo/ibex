import { certify, invariant, decreases, requires, type In, type i32 } from "@ibex/prelude";

// Sound binary search using `(lo + hi) >>> 1` halving.
export function lowerBound(arr: In<Int32Array>, len: i32, target: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= arr.length && len <= 1073741824);

    let lo: i32 = 0;
    let hi: i32 = len;
    while (lo < hi) {
        invariant(lo >= 0 && hi <= len && lo <= hi);
        decreases(hi - lo);
        const mid: i32 = ((lo + hi) >>> 1) | 0;
        if (arr[mid] < target) {
            lo = (mid + 1) | 0;
        } else {
            hi = mid;
        }
    }
    return lo;
}
