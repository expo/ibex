import { certify, requires, type In, type i32 } from "@ibex/prelude";

// True defect (non-termination at n = 2147483647): `(2147483646 + 2) | 0` wraps to `-2147483648 < n`!
export function wrapStepInfiniteAtI32Max(buf: In<Uint8Array>, n: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(n >= 0 && n <= buf.length);

    let acc: i32 = 0;
    for (let i: i32 = 0; i < n; i = (i + 2) | 0) {
        acc = (acc + buf[i]) | 0;
    }
    return acc;
}
