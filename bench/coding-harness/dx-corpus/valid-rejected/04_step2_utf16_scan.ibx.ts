import { certify, requires, type In, type i32 } from "@ibex/prelude";

// Sound stride-2 loop scanning UTF-16LE pairs with `i = (i + 2) | 0`.
export function countAsciiPairs(buf: In<Uint8Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= buf.length);

    let count: i32 = 0;
    for (let i: i32 = 0; i + 1 < len; i = (i + 2) | 0) {
        if (buf[i] < 128 && buf[i + 1] === 0) {
            count = (count + 1) | 0;
        }
    }
    return count;
}
