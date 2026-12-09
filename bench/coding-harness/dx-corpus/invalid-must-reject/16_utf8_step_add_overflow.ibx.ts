import { certify, invariant, decreases, requires, type In, type i32 } from "@ibex/prelude";

// True defect (i32 overflow trap): `i + step > len` overflows `i32` near I32_MAX.
export function countUtf8CodepointsOverflow(buf: In<Uint8Array>, len: i32): i32 {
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
        if (i + step > len) {
            i = len;
        } else {
            i = (i + step) | 0;
        }
        cps = (cps + 1) | 0;
    }
    return cps;
}
