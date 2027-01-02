// The largest big integers, and the largest texts of them. The very largest itself, 1n << 1073741823n, needs more memory than a program gets here.
const said = (f) => { try { return f(); } catch (e) { return e.name + ": " + e.message; } };
console.log(said(() => typeof (1n << 1073741824n)), said(() => typeof (3n << 1073741823n)));
console.log(said(() => 2n ** 1073741824n), said(() => (2n ** 100000n) >> 99990n), said(() => (-2n) ** 63n), said(() => 1n ** 99999999999999999999n));
for (const s of [0n, 1n, 31n, 32n, 33n, 63n, 64n]) console.log(String(1n << s), String(0xffffffffn << s), String(-0x80000001n << s), String((0x123456789abcdef0n << s) >> s));
console.log(said(() => (-3n) ** 677500000n), said(() => (2n ** 64n - 1n) ** 16777217n), String((2n ** 64n - 1n) ** 40n).length, String(3n ** 5000n).slice(0, 30));
console.log((0.5).toString(2), (-3.75).toString(4), BigInt.asUintN(8, -1n), 0n ** (1n << 70n), (1e21).toLocaleString("en-US", { minimumFractionDigits: 2 }));
