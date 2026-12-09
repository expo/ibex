import { certify, requires, type In, type Out, type i32 } from "@ibex/prelude";

function foldAscii(b: i32): i32 {
    if (b >= 65 && b <= 90) {
        return (b + 32) | 0;
    }
    return b;
}

function isBoundary(b: i32): i32 {
    if (b === 47 || b === 95 || b === 45 || b === 46) {
        return 1;
    }
    return 0;
}

// @ref LLP 0025#32-shared-modules-700900-loc-total-every-file--1500-lines — certified fuzzy path ranker
export function scoreFuzzyBatch(
    pathsBuf: In<Uint8Array>,
    pathStarts: In<Int32Array>,
    pathLens: In<Int32Array>,
    numPaths: i32,
    query: In<Uint8Array>,
    queryLen: i32,
    outScores: Out<Int32Array>,
): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(numPaths >= 0 && numPaths <= pathStarts.length);
    requires(numPaths <= pathLens.length && numPaths <= outScores.length);
    requires(queryLen >= 0 && queryLen <= query.length);

    const bufLen: i32 = pathsBuf.length;
    let matches: i32 = 0;

    for (let p: i32 = 0; p < numPaths; p++) {
        const start: i32 = pathStarts[p];
        const plen: i32 = pathLens[p];
        if (queryLen === 0) {
            outScores[p] = 100;
            matches = (matches + 1) | 0;
        } else if (start < 0 || plen < queryLen || start > (bufLen - plen)) {
            outScores[p] = -1;
        } else {
            let qi: i32 = 0;
            let score: i32 = 0;
            let streak: i32 = 0;
            let prevByte: i32 = 47;
            let lastMatchPos: i32 = -1;

            for (let off: i32 = 0; off < plen; off++) {
                const pos: i32 = (start + off) | 0;
                const raw: i32 = pathsBuf[pos];
                if (qi < queryLen) {
                    const qc: i32 = foldAscii(query[qi]);
                    const pc: i32 = foldAscii(raw);
                    if (pc === qc) {
                        let bonus: i32 = 16;
                        if (isBoundary(prevByte) !== 0) {
                            bonus = (bonus + 24) | 0;
                        } else if (raw >= 65 && raw <= 90 && prevByte >= 97 && prevByte <= 122) {
                            bonus = (bonus + 18) | 0;
                        }
                        if (lastMatchPos === (off - 1)) {
                            streak = (streak + 1) | 0;
                            bonus = (bonus + (streak * 12)) | 0;
                        } else {
                            streak = 0;
                        }
                        if (raw === query[qi]) {
                            bonus = (bonus + 2) | 0;
                        }
                        score = (score + bonus) | 0;
                        lastMatchPos = off;
                        qi = (qi + 1) | 0;
                    }
                }
                prevByte = raw;
            }
            if (qi === queryLen) {
                score = (score - plen) | 0;
                if (score < 0) {
                    score = 0;
                }
                outScores[p] = score;
                matches = (matches + 1) | 0;
            } else {
                outScores[p] = -1;
            }
        }
    }
    return matches;
}
