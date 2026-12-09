// Idiomatic TypeScript SSE framer for `bun-aot-idiomatic` (`LLP 0025` §2.1).
// Exact same interface and FNV-1a-32 digest as `kernels/sse_frame.ibx.ts`.

export function scanSseFrames(
  buf: Uint8Array,
  len: number,
  outSpans: Int32Array,
  outCap: number,
  outMeta: Int32Array,
): number {
  let count = 0;
  let lineStart = 0;
  let hash = outMeta[1] | 0;

  while (lineStart < len) {
    const nl = buf.indexOf(10, lineStart);
    if (nl === -1 || nl >= len) break;
    let lineEnd = nl;
    if (lineEnd > lineStart && buf[lineEnd - 1] === 13) lineEnd--;
    if (
      lineEnd - lineStart >= 5 &&
      buf[lineStart] === 100 &&
      buf[lineStart + 1] === 97 &&
      buf[lineStart + 2] === 116 &&
      buf[lineStart + 3] === 97 &&
      buf[lineStart + 4] === 58
    ) {
      let pStart = lineStart + 5;
      if (pStart < lineEnd && buf[pStart] === 32) pStart++;
      const pLen = lineEnd - pStart;
      if (count < outCap) {
        const slot = count << 1;
        outSpans[slot] = pStart;
        outSpans[slot + 1] = pLen;
      }
      count++;
      for (let j = pStart; j < lineEnd; j++) {
        hash = Math.imul(hash ^ buf[j], 16777619);
      }
      hash = Math.imul(hash ^ 10, 16777619);
    }
    lineStart = nl + 1;
  }

  outMeta[0] = lineStart;
  outMeta[1] = hash;
  return count;
}
