import { certify, invariant, decreases, requires, type In, type i32 } from "@ibex/prelude";

// Sound overflow-free UTF-8 codepoint scanner with variable 1..4 byte stride.
export function countUtf8Codepoints(buf: In<Uint8Array>, len: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= buf.length);

    let i: i32 = 0;
    let cps: i32 = 0;
    while (i < len) {
        invariant(i >= 0 && i <= len);
        decreases(len - i);
        const lead: i32 = buf[i];
        let step: i32 = 1;
        if ((lead & 0xe0) === 0xc0) step = 2;
        else if ((lead & 0xf0) === 0xe0) step = 3;
        else if ((lead & 0xf8) === 0xf0) step = 4;
        if (step > len - i) {
            i = len;
        } else {
            i = (i + step) | 0;
        }
        cps = (cps + 1) | 0;
    }
    return cps;
}
