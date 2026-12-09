import { certify, requires, type In, type i32 } from "@ibex/prelude";

// Sound CRC32 lookup using `& 255` bitmask into 256-entry table.
export function crc32Step(buf: In<Uint8Array>, len: i32, table: In<Int32Array>, seed: i32): i32 {
    certify("no-alloc", "bounds-eliminated", "no-trap", "terminates");
    requires(len >= 0 && len <= buf.length);
    requires(table.length >= 256);

    let crc: i32 = seed;
    for (let i: i32 = 0; i < len; i++) {
        const idx: i32 = ((crc ^ buf[i]) & 255) | 0;
        crc = (table[idx] ^ (crc >>> 8)) | 0;
    }
    return crc;
}
