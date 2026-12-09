import { certify, invariant, decreases, requires, type In, type InOut, type i32 } from "@ibex/prelude";

// Sound KMP prefix-table builder (fallback chain terminates because `pi[k - 1] < k`).
export function buildKmpPrefix(pat: In<Uint8Array>, len: i32, pi: InOut<Int32Array>): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 1 && len <= pat.length && len <= pi.length);

    pi[0] = 0;
    let k: i32 = 0;
    for (let i: i32 = 1; i < len; i++) {
        while (k > 0 && pat[k] !== pat[i]) {
            invariant(k >= 0 && k < i);
            decreases(k);
            k = pi[k - 1];
        }
        if (pat[k] === pat[i]) {
            k = (k + 1) | 0;
        }
        pi[i] = k;
    }
    return len;
}
