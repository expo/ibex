import { certify, invariant, decreases, requires, type In, type Out, type i32 } from "@ibex/prelude";

// True defect (i32 overflow trap): `si + 1 < srcLen` and `di + runLen > dstCap` overflow `i32` near I32_MAX.
export function rleDecodeOverflow(src: In<Uint8Array>, srcLen: i32, dst: Out<Uint8Array>, dstCap: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(srcLen >= 0 && srcLen <= src.length);
    requires(dstCap >= 0 && dstCap <= dst.length);

    let si: i32 = 0;
    let di: i32 = 0;
    while (si + 1 < srcLen) {
        invariant(si >= 0 && si <= srcLen && di >= 0 && di <= dstCap);
        decreases(srcLen - si);
        const runLen: i32 = src[si];
        const val: i32 = src[si + 1];
        si = (si + 2) | 0;
        if (di + runLen > dstCap) {
            return -1;
        }
        for (let k: i32 = 0; k < runLen; k++) {
            dst[(di + k) | 0] = val;
        }
        di = (di + runLen) | 0;
    }
    return di;
}
