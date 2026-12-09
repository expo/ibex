import { certify, requires, type In, type i32 } from "@ibex/prelude";

// True defect: lookahead `buf[i + 1]` overflows by 1 on final iteration `i === len - 1`.
export function lookaheadOob(buf: In<Uint8Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= buf.length);
    let pairs: i32 = 0;
    for (let i: i32 = 0; i < len; i++) {
        if (buf[i] === 13 && buf[i + 1] === 10) {
            pairs = (pairs + 1) | 0;
        }
    }
    return pairs;
}
