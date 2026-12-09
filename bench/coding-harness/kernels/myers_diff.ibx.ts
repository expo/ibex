import { certify, invariant, decreases, requires, type In, type InOut, type Out, type i32 } from "@ibex/prelude";

// @ref LLP 0025#32-shared-modules-700900-loc-total-every-file--1500-lines — certified line hasher & Myers diff
export function hashLines(
    buf: In<Uint8Array>,
    len: i32,
    outHashes: Out<Int32Array>,
    outStarts: Out<Int32Array>,
    outLens: Out<Int32Array>,
    maxLines: i32,
): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(len >= 0 && len <= buf.length);
    requires(maxLines >= 0 && maxLines <= outHashes.length);
    requires(maxLines <= outStarts.length && maxLines <= outLens.length);

    let count: i32 = 0;
    let start: i32 = 0;
    let h: i32 = -2128831035;

    for (let i: i32 = 0; i < len; i++) {
        const b: i32 = buf[i];
        if (b === 10) {
            if (count < maxLines) {
                outHashes[count] = h;
                outStarts[count] = start;
                outLens[count] = (i - start) | 0;
                count = (count + 1) | 0;
            }
            start = (i + 1) | 0;
            h = -2128831035;
        } else {
            h = Math.imul((h ^ b) | 0, 16777619) | 0;
        }
    }
    if (start < len && count < maxLines) {
        outHashes[count] = h;
        outStarts[count] = start;
        outLens[count] = (len - start) | 0;
        count = (count + 1) | 0;
    }
    return count;
}

/**
 * Bounded Myers O((N+M)D) line diff over pre-hashed lines (`aHashes[0..n)`, `bHashes[0..m)`).
 * Encodes forward edit operations into `outOps[0..k)`:
 *   - `0 << 24 | aIdx` (keep)
 *   - `1 << 24 | aIdx` (delete from old)
 *   - `2 << 24 | bIdx` (insert from new)
 * Returns number of emitted ops (`>= 0`), or `-1` if edit distance exceeds `maxD` or `outCap`.
 */
export function myersDiffLines(
    aHashes: In<Int32Array>,
    n: i32,
    bHashes: In<Int32Array>,
    m: i32,
    scratchV: InOut<Int32Array>,
    trace: InOut<Int32Array>,
    maxD: i32,
    outOps: InOut<Int32Array>,
    outCap: i32,
): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates", "bit-exact");
    requires(n >= 0 && n <= aHashes.length && n <= 65536);
    requires(m >= 0 && m <= bHashes.length && m <= 65536);
    requires(maxD >= 1 && maxD <= 256);
    requires(scratchV.length >= 2 * maxD + 3);
    requires(trace.length >= (maxD + 1) * (2 * maxD + 3));
    requires(outCap >= 0 && outCap <= outOps.length && outCap <= 131072);

    const width: i32 = (2 * maxD + 3) | 0;
    const offset: i32 = (maxD + 1) | 0;
    for (let i: i32 = 0; i < width; i++) {
        scratchV[i] = 0;
    }

    let foundD: i32 = -1;
    for (let d: i32 = 0; d <= maxD; d++) {
        const rowBase: i32 = (d * width) | 0;
        const rowEnd: i32 = (rowBase + width) | 0;
        if (rowBase < 0 || rowEnd < rowBase || rowEnd > trace.length) {
            return -1;
        }
        let dst: i32 = rowBase;
        for (let i: i32 = 0; i < width; i++) {
            if (dst >= 0 && dst < rowEnd) {
                trace[dst] = scratchV[i];
            }
            dst = (dst + 1) | 0;
        }

        for (let step: i32 = 0; step <= d; step++) {
            const k: i32 = ((step * 2) - d) | 0;
            const idx: i32 = (offset + k) | 0;
            if (idx < 1 || idx + 1 >= width) {
                return -1;
            }
            let x: i32 = 0;
            if (k === (0 - d) || (k !== d && scratchV[idx - 1] < scratchV[idx + 1])) {
                x = scratchV[idx + 1];
            } else {
                x = (scratchV[idx - 1] + 1) | 0;
            }
            let y: i32 = (x - k) | 0;
            if (x < 0) { x = 0; }
            if (y < 0) { y = 0; }
            if (x < n && y < m) {
                while (x < n && y < m && aHashes[x] === bHashes[y]) {
                    invariant(x >= 0 && x <= n && y >= 0 && y <= m);
                    decreases(n - x);
                    x = (x + 1) | 0;
                    y = (y + 1) | 0;
                }
            }
            scratchV[idx] = x;
            if (x >= n && y >= m) {
                foundD = d;
                break;
            }
        }
        if (foundD >= 0) {
            break;
        }
    }

    if (foundD < 0 || foundD > maxD) {
        return -1;
    }

    // Backtrack edit script in reverse order into `outOps[0..opCount)`.
    let x: i32 = n;
    let y: i32 = m;
    let opCount: i32 = 0;
    for (let rev: i32 = 0; rev < foundD; rev++) {
        const d: i32 = (foundD - rev) | 0;

        const rowBase: i32 = (d * width) | 0;
        const k: i32 = (x - y) | 0;
        if (k < (0 - d) || k > d) {
            return -1;
        }
        const idx: i32 = (offset + k) | 0;
        const leftIdx: i32 = (rowBase + idx - 1) | 0;
        const rightIdx: i32 = (rowBase + idx + 1) | 0;
        if (leftIdx < 0 || rightIdx < 0 || leftIdx >= trace.length || rightIdx >= trace.length) {
            return -1;
        }
        let prevK: i32 = (k - 1) | 0;
        if (k === (0 - d) || (k !== d && trace[leftIdx] < trace[rightIdx])) {
            prevK = (k + 1) | 0;
        }
        const prevSlot: i32 = (rowBase + offset + prevK) | 0;
        if (prevSlot < 0 || prevSlot >= trace.length) {
            return -1;
        }
        let prevX: i32 = trace[prevSlot];
        if (prevX < 0) { prevX = 0; }
        if (prevX > n) { prevX = n; }
        let prevY: i32 = (prevX - prevK) | 0;
        if (prevY < 0) { prevY = 0; }
        if (prevY > m) { prevY = m; }

        while (x > prevX && y > prevY) {
            invariant(x >= 0 && x <= n && y >= 0 && y <= m);
            invariant(opCount >= 0 && opCount <= outCap);
            decreases(x);
            x = (x - 1) | 0;
            y = (y - 1) | 0;
            if (opCount >= outCap) {
                return -1;
            }
            outOps[opCount] = x;
            opCount = (opCount + 1) | 0;
        }
        if (x > prevX) {
            x = (x - 1) | 0;
            if (opCount >= outCap) {
                return -1;
            }
            outOps[opCount] = ((1 << 24) | x) | 0;
            opCount = (opCount + 1) | 0;
        } else if (y > prevY) {
            y = (y - 1) | 0;
            if (opCount >= outCap) {
                return -1;
            }
            outOps[opCount] = ((2 << 24) | y) | 0;
            opCount = (opCount + 1) | 0;
        }
    }

    while (x > 0 && y > 0) {
        invariant(x >= 0 && x <= n && y >= 0 && y <= m);
        invariant(opCount >= 0 && opCount <= outCap);
        decreases(x);
        x = (x - 1) | 0;
        y = (y - 1) | 0;
        if (opCount >= outCap) {
            return -1;
        }
        outOps[opCount] = x;
        opCount = (opCount + 1) | 0;
    }

    // Reverse `outOps[0..opCount)` in place into forward order.
    let lo: i32 = 0;
    let hi: i32 = (opCount - 1) | 0;
    while (lo < hi) {
        invariant(lo >= 0 && hi < outCap && lo <= hi + 1);
        decreases(hi - lo);
        const tmp: i32 = outOps[lo];
        outOps[lo] = outOps[hi];
        outOps[hi] = tmp;
        lo = (lo + 1) | 0;
        hi = (hi - 1) | 0;
    }
    return opCount;
}
