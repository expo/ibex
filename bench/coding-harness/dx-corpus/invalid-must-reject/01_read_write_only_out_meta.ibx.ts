import { certify, requires, type In, type Out, type i32 } from "@ibex/prelude";

// True defect (IBX1044): reads caller's write-only `Out<Int32Array>` parameter `outMeta[1]`.
export function scanBadOutRead(buf: In<Uint8Array>, len: i32, outMeta: Out<Int32Array>): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= buf.length);
    requires(outMeta.length >= 2);

    let hash: i32 = outMeta[1];
    for (let i: i32 = 0; i < len; i++) {
        hash = Math.imul((hash ^ buf[i]) | 0, 16777619) | 0;
    }
    outMeta[0] = len;
    outMeta[1] = hash;
    return hash;
}
