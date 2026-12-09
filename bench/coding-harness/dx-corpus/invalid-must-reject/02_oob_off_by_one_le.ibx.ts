import { certify, type In, type i32 } from "@ibex/prelude";

// True defect: classic off-by-one `i <= len` out-of-bounds read at `i === buf.length`.
export function sumOffByOne(buf: In<Uint8Array>): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    let acc: i32 = 0;
    const len: i32 = buf.length;
    for (let i: i32 = 0; i <= len; i++) {
        acc = (acc + buf[i]) | 0;
    }
    return acc;
}
