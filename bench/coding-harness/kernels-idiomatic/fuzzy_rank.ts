// Idiomatic TypeScript fuzzy path ranker for `bun-aot-idiomatic` (`LLP 0025` §2.1).
// Exact same interface and scoring formula as `kernels/fuzzy_rank.ibx.ts`.

export function scoreFuzzyBatch(
  pathsBuf: Uint8Array,
  pathStarts: Int32Array,
  pathLens: Int32Array,
  numPaths: number,
  query: Uint8Array,
  queryLen: number,
  outScores: Int32Array,
): number {
  const bufLen = pathsBuf.length;
  if (queryLen === 0) {
    outScores.fill(100, 0, numPaths);
    return numPaths;
  }
  const qFold = new Uint8Array(queryLen);
  for (let i = 0; i < queryLen; i++) {
    const b = query[i];
    qFold[i] = b >= 65 && b <= 90 ? b + 32 : b;
  }

  let matches = 0;
  for (let p = 0; p < numPaths; p++) {
    const start = pathStarts[p];
    const plen = pathLens[p];
    if (start < 0 || plen < queryLen || start > bufLen - plen) {
      outScores[p] = -1;
      continue;
    }
    let qi = 0;
    let score = 0;
    let streak = 0;
    let prevByte = 47;
    let lastMatchPos = -1;
    let qc = qFold[0];

    for (let off = 0; off < plen; off++) {
      const raw = pathsBuf[start + off];
      const pc = raw >= 65 && raw <= 90 ? raw + 32 : raw;
      if (pc === qc) {
        let bonus = 16;
        if (prevByte === 47 || prevByte === 95 || prevByte === 45 || prevByte === 46) {
          bonus += 24;
        } else if (raw >= 65 && raw <= 90 && prevByte >= 97 && prevByte <= 122) {
          bonus += 18;
        }
        if (lastMatchPos === off - 1) {
          streak++;
          bonus += streak * 12;
        } else {
          streak = 0;
        }
        if (raw === query[qi]) bonus += 2;
        score += bonus;
        lastMatchPos = off;
        qi++;
        if (qi === queryLen) break;
        qc = qFold[qi];
      }
      prevByte = raw;
    }
    if (qi === queryLen) {
      score = score - plen;
      outScores[p] = score < 0 ? 0 : score;
      matches++;
    } else {
      outScores[p] = -1;
    }
  }
  return matches;
}
