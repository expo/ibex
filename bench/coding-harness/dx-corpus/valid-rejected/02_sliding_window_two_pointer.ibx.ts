import { certify, invariant, decreases, requires, type In, type i32 } from "@ibex/prelude";

// Sound two-pointer sliding window finding minimal subarray length with sum >= target.
export function minSubarrayLen(arr: In<Int32Array>, len: i32, target: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= arr.length && len <= 100000);

    let left: i32 = 0;
    let sum: i32 = 0;
    let best: i32 = (len + 1) | 0;
    for (let right: i32 = 0; right < len; right++) {
        sum = (sum + arr[right]) | 0;
        while (sum >= target && left <= right) {
            invariant(left >= 0 && left <= right + 1);
            decreases(right + 1 - left);
            const w: i32 = ((right - left) + 1) | 0;
            if (w < best) best = w;
            sum = (sum - arr[left]) | 0;
            left = (left + 1) | 0;
        }
    }
    return best > len ? 0 : best;
}
