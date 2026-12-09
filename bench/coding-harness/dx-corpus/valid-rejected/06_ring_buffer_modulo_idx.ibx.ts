import { certify, requires, type In, type Out, type i32 } from "@ibex/prelude";

// Sound ring-buffer copy using `(head + i) % cap`.
export function writeRing(
    ring: Out<Uint8Array>,
    cap: i32,
    head: i32,
    src: In<Uint8Array>,
    n: i32,
): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(cap >= 1 && cap <= ring.length && cap <= 65536);
    requires(head >= 0 && head < cap);
    requires(n >= 0 && n <= src.length && n <= cap);

    for (let i: i32 = 0; i < n; i++) {
        const slot: i32 = ((head + i) % cap) | 0;
        ring[slot] = src[i];
    }
    return ((head + n) % cap) | 0;
}
