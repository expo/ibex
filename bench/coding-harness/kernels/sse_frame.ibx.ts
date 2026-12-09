import { certify, requires, type In, type InOut, type Out, type i32 } from "@ibex/prelude";

// @ref LLP 0025#32-shared-modules-700900-loc-total-every-file--1500-lines — certified streaming SSE framer
export function scanSseFrames(
    buf: In<Uint8Array>,
    len: i32,
    outSpans: Out<Int32Array>,
    outCap: i32,
    outMeta: InOut<Int32Array>,
): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(len >= 0 && len <= buf.length);
    requires(outCap >= 0 && outCap <= 524288 && outCap * 2 <= outSpans.length);
    requires(outMeta.length >= 2);

    let count: i32 = 0;
    let lineStart: i32 = 0;
    let hash: i32 = outMeta[1];

    for (let i: i32 = 0; i < len; i++) {
        if (buf[i] === 10) {
            let lineEnd: i32 = i;
            if (lineEnd > lineStart && buf[lineEnd - 1] === 13) {
                lineEnd = (lineEnd - 1) | 0;
            }
            const lineLen: i32 = (lineEnd - lineStart) | 0;
            // Match ASCII prefix "data:" (100, 97, 116, 97, 58)
            if (
                lineLen >= 5 &&
                lineStart >= 0 &&
                lineStart + 4 < len &&
                buf[lineStart] === 100 &&
                buf[lineStart + 1] === 97 &&
                buf[lineStart + 2] === 116 &&
                buf[lineStart + 3] === 97 &&
                buf[lineStart + 4] === 58
            ) {
                let pStart: i32 = (lineStart + 5) | 0;
                if (pStart < lineEnd && buf[pStart] === 32) {
                    pStart = (pStart + 1) | 0;
                }
                const pLen: i32 = (lineEnd - pStart) | 0;
                if (count < outCap) {
                    const slot: i32 = (count * 2) | 0;
                    outSpans[slot] = pStart;
                    outSpans[slot + 1] = pLen;
                }
                count = (count + 1) | 0;
                for (let j: i32 = pStart; j < lineEnd; j++) {
                    hash = Math.imul((hash ^ buf[j]) | 0, 16777619) | 0;
                }
                hash = Math.imul((hash ^ 10) | 0, 16777619) | 0;
            }
            lineStart = (i + 1) | 0;
        }
    }

    outMeta[0] = lineStart;
    outMeta[1] = hash;
    return count;
}
