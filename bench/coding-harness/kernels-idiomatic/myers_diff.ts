// Idiomatic TypeScript line hasher & Myers diff for `bun-aot-idiomatic` (`LLP 0025` §2.1).
// Exact same interface and edit-script encoding as `kernels/myers_diff.ibx.ts`.

export function hashLines(
  buf: Uint8Array,
  len: number,
  outHashes: Int32Array,
  outStarts: Int32Array,
  outLens: Int32Array,
  maxLines: number,
): number {
  let count = 0;
  let start = 0;
  while (start < len && count < maxLines) {
    const nl = buf.indexOf(10, start);
    const end = nl === -1 || nl >= len ? len : nl;
    let h = -2128831035;
    for (let i = start; i < end; i++) {
      h = Math.imul(h ^ buf[i], 16777619);
    }
    outHashes[count] = h;
    outStarts[count] = start;
    outLens[count] = end - start;
    count++;
    if (nl === -1 || nl >= len) break;
    start = nl + 1;
  }
  return count;
}

export function myersDiffLines(
  aHashes: Int32Array,
  n: number,
  bHashes: Int32Array,
  m: number,
  scratchV: Int32Array,
  trace: Int32Array,
  maxD: number,
  outOps: Int32Array,
  outCap: number,
): number {
  const width = 2 * maxD + 3;
  const offset = maxD + 1;
  scratchV.fill(0, 0, width);

  let foundD = -1;
  for (let d = 0; d <= maxD; d++) {
    trace.set(scratchV.subarray(0, width), d * width);
    for (let k = -d; k <= d; k += 2) {
      const idx = offset + k;
      let x =
        k === -d || (k !== d && scratchV[idx - 1] < scratchV[idx + 1])
          ? scratchV[idx + 1]
          : scratchV[idx - 1] + 1;
      let y = x - k;
      if (x < 0) x = 0;
      if (y < 0) y = 0;
      while (x < n && y < m && aHashes[x] === bHashes[y]) {
        x++;
        y++;
      }
      scratchV[idx] = x;
      if (x >= n && y >= m) {
        foundD = d;
        break;
      }
    }
    if (foundD >= 0) break;
  }
  if (foundD < 0) return -1;

  let x = n;
  let y = m;
  let opCount = 0;
  for (let d = foundD; d > 0; d--) {
    const rowBase = d * width;
    const k = x - y;
    if (k < -d || k > d) return -1;
    const idx = offset + k;
    const prevK =
      k === -d || (k !== d && trace[rowBase + idx - 1] < trace[rowBase + idx + 1])
        ? k + 1
        : k - 1;
    let prevX = trace[rowBase + offset + prevK];
    if (prevX < 0) prevX = 0;
    if (prevX > n) prevX = n;
    let prevY = prevX - prevK;
    if (prevY < 0) prevY = 0;
    if (prevY > m) prevY = m;

    while (x > prevX && y > prevY) {
      x--;
      y--;
      if (opCount >= outCap) return -1;
      outOps[opCount++] = x;
    }
    if (x > prevX) {
      x--;
      if (opCount >= outCap) return -1;
      outOps[opCount++] = (1 << 24) | x;
    } else if (y > prevY) {
      y--;
      if (opCount >= outCap) return -1;
      outOps[opCount++] = (2 << 24) | y;
    }
  }
  while (x > 0 && y > 0) {
    x--;
    y--;
    if (opCount >= outCap) return -1;
    outOps[opCount++] = x;
  }

  for (let lo = 0, hi = opCount - 1; lo < hi; lo++, hi--) {
    const tmp = outOps[lo];
    outOps[lo] = outOps[hi];
    outOps[hi] = tmp;
  }
  return opCount;
}
