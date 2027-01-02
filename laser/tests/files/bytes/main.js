// Uint8Array.fromBase64, toBase64, fromHex, toHex and the two that write into an array, with texts of every length and every kind of end
let seed = 7; const rnd = n => (seed = (seed * 1103515245 + 12345) >>> 0, (seed >>> 8) % n);
const show = f => { try { const r = f(); return r instanceof Uint8Array ? "[" + r.join() + "]" : typeof r === "string" ? r : JSON.stringify(r); } catch (e) { return e.name; } };
let sum = 0, shown = 0; const note = s => { for (let i = 0; i < s.length; i++) sum = (sum * 31 + s.charCodeAt(i)) | 0; if (shown++ < 40) console.log(s); };
for (let n = 0; n < 130; n++) {
	const a = new Uint8Array(n); for (let i = 0; i < n; i++) a[i] = rnd(256);
	for (const how of [undefined, {}, { alphabet: "base64url" }, { omitPadding: true }, { alphabet: "base64url", omitPadding: 1 }]) { const t = a.toBase64(how); note(t); note(show(() => Uint8Array.fromBase64(t, how))); }
	const h = a.toHex(); note(h); note(String(Uint8Array.fromHex(h).toHex() === h)); note(show(() => Uint8Array.fromHex(h.toUpperCase().slice(1))));
}
const letters = "ABCDabcd0189+/-_== \n\t\f\r\v\u00a0é\u20ac=A=";
const lasts = ["loose", "strict", "stop-before-partial", undefined, "other", null];
for (let k = 0; k < 6000; k++) {
	let t = ""; for (let i = rnd(14); i > 0; i--) t += letters[rnd(rnd(3) ? 12 : letters.length)];
	const how = { alphabet: ["base64", "base64url", undefined][rnd(3)], lastChunkHandling: lasts[rnd(rnd(4) ? 3 : 6)] };
	note(show(() => Uint8Array.fromBase64(t, how)));
	const into = new Uint8Array(rnd(9)); note(show(() => into.setFromBase64(t, how)) + into.join());
	let h = ""; for (let i = rnd(10); i > 0; i--) h += "0123456789abcdefABCDEF"[rnd(22)]; if (!rnd(5)) h += "g "; note(show(() => into.setFromHex(h)) + into.join());
}
const order = []; const spy = { get alphabet() { order.push("alphabet"); return "base64"; }, get lastChunkHandling() { order.push("last"); return "loose"; }, get omitPadding() { order.push("omit"); return 0; } };
Uint8Array.fromBase64("AAAA", spy); new Uint8Array(3).toBase64(spy); console.log(order.join());
for (const f of [() => Uint8Array.fromBase64(1), () => Uint8Array.fromBase64("", 1), () => Uint8Array.fromBase64("", null), () => new Uint8Array(1).toBase64.call(new Int8Array(2)), () => Uint8Array.fromHex(), () => Uint8Array.fromBase64(new String("AAAA")),
	() => { const a = new Uint8Array(4); return a.setFromBase64("AAAA", { get alphabet() { structuredClone(a.buffer, { transfer: [a.buffer] }); return "base64"; } }); }]) console.log(show(f));
console.log(sum, shown, Object.getOwnPropertyNames(Uint8Array.prototype).sort().join(), Uint8Array.fromBase64.length, Uint8Array.prototype.toHex.length, "fromHex" in Int8Array);
