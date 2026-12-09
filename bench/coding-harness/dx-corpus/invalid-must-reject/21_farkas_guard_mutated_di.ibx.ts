import { certify, requires, type In, type Out, type i32 } from "@ibex/prelude";

// True defect (mutated `di` invalidates Farkas guard `runLen <= dstCap - di` -> OOB write!).
export function farkasGuardMutatedDi(src: In<Uint8Array>, dst: Out<Uint8Array>, dstCap: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(src.length >= 1);
    requires(dstCap >= 0 && dstCap <= dst.length);

    let di: i32 = 0;
    const runLen: i32 = src[0];
    if (runLen > dstCap - di) {
        return -1;
    }
    for (let k: i32 = 0; k < runLen; k++) {
        di = (di + 1) | 0;
        dst[(di + k) | 0] = 1;
    }
    return di;
}
