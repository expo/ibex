import { certify, requires, type In, type Out, type i32 } from "@ibex/prelude";

// @ref LLP 0025#32-shared-modules-700900-loc-total-every-file--1500-lines — certified content grep & TUI diff kernels

function foldByte(b: i32, ignoreCase: i32): i32 {
    if (ignoreCase !== 0 && b >= 65 && b <= 90) {
        return (b + 32) | 0;
    }
    return b;
}

/**
 * Scan `buf[0..len)` for literal needle `pat[0..patLen)` and write 1-based matching line numbers
 * into `outLines[0..maxOut)`. Returns total matched lines in `buf`.
 */
export function grepLiteralLines(
    buf: In<Uint8Array>,
    len: i32,
    pat: In<Uint8Array>,
    patLen: i32,
    ignoreCase: i32,
    outLines: Out<Int32Array>,
    maxOut: i32,
): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(len >= 0 && len <= buf.length);
    requires(patLen >= 1 && patLen <= pat.length && patLen <= 256);
    requires(maxOut >= 0 && maxOut <= outLines.length);

    if (len < patLen) {
        return 0;
    }
    const first: i32 = foldByte(pat[0], ignoreCase);
    let lineNum: i32 = 1;
    let lastMatchedLine: i32 = 0;
    let matches: i32 = 0;
    const limit: i32 = (len - patLen) | 0;

    for (let i: i32 = 0; i <= limit; i++) {
        const b: i32 = buf[i];
        if (b === 10) {
            lineNum = (lineNum + 1) | 0;
        } else if (lineNum !== lastMatchedLine && foldByte(b, ignoreCase) === first) {
            let ok: i32 = 1;
            for (let j: i32 = 1; j < patLen; j++) {
                const pos: i32 = (i + j) | 0;
                if (pos < 0 || pos >= len || foldByte(buf[pos], ignoreCase) !== foldByte(pat[j], ignoreCase)) {
                    ok = 0;
                    break;
                }
            }
            if (ok !== 0) {
                if (matches < maxOut) {
                    outLines[matches] = lineNum;
                }
                matches = (matches + 1) | 0;
                lastMatchedLine = lineNum;
            }
        }
    }
    return matches;
}

/**
 * Diff two packed terminal cell grids (`prevCells`, `nextCells`, each cell encoded as
 * `(style << 21) | codepoint`) and write contiguous dirty spans `(row, colStart, colLen)`
 * into `outRuns[0..maxRuns*3)`. Returns number of dirty runs.
 */
export function diffTerminalGrid(
    prevCells: In<Int32Array>,
    nextCells: In<Int32Array>,
    rows: i32,
    cols: i32,
    outRuns: Out<Int32Array>,
    maxRuns: i32,
): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(rows >= 0 && rows <= 256);
    requires(cols >= 0 && cols <= 512);
    requires(rows * cols <= prevCells.length && rows * cols <= nextCells.length);
    requires(maxRuns >= 0 && maxRuns <= 32768 && maxRuns * 3 <= outRuns.length);

    let runs: i32 = 0;
    for (let r: i32 = 0; r < rows; r++) {
        const rowOff: i32 = (r * cols) | 0;
        let runStart: i32 = -1;
        for (let c: i32 = 0; c < cols; c++) {
            const idx: i32 = (rowOff + c) | 0;
            let dirty: i32 = 0;
            if (idx >= 0 && idx < prevCells.length && idx < nextCells.length) {
                if (prevCells[idx] !== nextCells[idx]) {
                    dirty = 1;
                }
            }
            if (dirty !== 0) {
                if (runStart < 0) {
                    runStart = c;
                }
            } else if (runStart >= 0) {
                if (runs >= 0 && runs < maxRuns) {
                    const slot: i32 = (runs * 3) | 0;
                    outRuns[slot] = r;
                    outRuns[slot + 1] = runStart;
                    outRuns[slot + 2] = (c - runStart) | 0;
                }
                runs = (runs + 1) | 0;
                runStart = -1;
            }
        }
        if (runStart >= 0) {
            if (runs >= 0 && runs < maxRuns) {
                const slot: i32 = (runs * 3) | 0;
                outRuns[slot] = r;
                outRuns[slot + 1] = runStart;
                outRuns[slot + 2] = (cols - runStart) | 0;
            }
            runs = (runs + 1) | 0;
        }
    }
    return runs;
}
