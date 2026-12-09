import { certify, invariant, decreases, requires, type In, type Out, type i32 } from "@ibex/prelude";

// Sound overflow-free RLE decoder reading (count, byte) pairs and writing guarded runs to `dst`.
export function rleDecode(src: In<Uint8Array>, srcLen: i32, dst: Out<Uint8Array>, dstCap: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(srcLen >= 0 && srcLen <= src.length);
    requires(dstCap >= 0 && dstCap <= dst.length);

    let si: i32 = 0;
    let di: i32 = 0;
    while (si < srcLen - 1) {
        invariant(si >= 0 && si <= srcLen && di >= 0 && di <= dstCap);
        decreases(srcLen - si);
        const runLen: i32 = src[si];
        const val: i32 = src[si + 1];
        si = (si + 2) | 0;
        if (runLen > dstCap - di) {
            return -1;
        }
        for (let k: i32 = 0; k < runLen; k++) {
            dst[(di + k) | 0] = val;
        }
        di = (di + runLen) | 0;
    }
    return di;
}
