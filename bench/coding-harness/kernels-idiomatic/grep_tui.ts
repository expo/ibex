// Idiomatic JS/TS mirror of `kernels/grep_tui.ibx.ts` for `bun-aot-idiomatic`.

function foldByte(b: number, ignoreCase: number): number {
  return ignoreCase !== 0 && b >= 65 && b <= 90 ? b + 32 : b;
}

export function grepLiteralLines(
  buf: Uint8Array,
  len: number,
  pat: Uint8Array,
  patLen: number,
  ignoreCase: number,
  outLines: Int32Array,
  maxOut: number,
): number {
  if (len < patLen || patLen <= 0) return 0;
  const first = foldByte(pat[0], ignoreCase);
  let lineNum = 1;
  let lastMatchedLine = 0;
  let matches = 0;
  const limit = len - patLen;
  for (let i = 0; i <= limit; i++) {
    const b = buf[i];
    if (b === 10) {
      lineNum++;
    } else if (lineNum !== lastMatchedLine && foldByte(b, ignoreCase) === first) {
      let ok = true;
      for (let j = 1; j < patLen; j++) {
        if (foldByte(buf[i + j], ignoreCase) !== foldByte(pat[j], ignoreCase)) {
          ok = false;
          break;
        }
      }
      if (ok) {
        if (matches < maxOut) outLines[matches] = lineNum;
        matches++;
        lastMatchedLine = lineNum;
      }
    }
  }
  return matches;
}

export function diffTerminalGrid(
  prevCells: Int32Array,
  nextCells: Int32Array,
  rows: number,
  cols: number,
  outRuns: Int32Array,
  maxRuns: number,
): number {
  let runs = 0;
  for (let r = 0; r < rows; r++) {
    const rowOff = r * cols;
    let runStart = -1;
    for (let c = 0; c < cols; c++) {
      const idx = rowOff + c;
      if (prevCells[idx] !== nextCells[idx]) {
        if (runStart < 0) runStart = c;
      } else if (runStart >= 0) {
        if (runs < maxRuns) {
          const slot = runs * 3;
          outRuns[slot] = r;
          outRuns[slot + 1] = runStart;
          outRuns[slot + 2] = c - runStart;
        }
        runs++;
        runStart = -1;
      }
    }
    if (runStart >= 0) {
      if (runs < maxRuns) {
        const slot = runs * 3;
        outRuns[slot] = r;
        outRuns[slot + 1] = runStart;
        outRuns[slot + 2] = cols - runStart;
      }
      runs++;
    }
  }
  return runs;
}
