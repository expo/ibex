// Every property of every built-in object, with its flags. What only one of the two engines has is left out below, by name.
const seen = new Map(), lines = [];
// What this engine doesn't have, and Node does.
const without = new Set("Error.prepareStackTrace Array.fromAsync ArrayBuffer.prototype.resize Iterator.prototype.[Symbol.dispose]".split(" "));
for (const k of "anchor big blink bold fixed fontcolor fontsize italics link small strike sub sup".split(" ")) without.add("String.prototype." + k);
for (const k of "$& $' $+ $` $_ $1 $2 $3 $4 $5 $6 $7 $8 $9 input lastMatch lastParen leftContext rightContext".split(" ")) without.add("RegExp." + (/^[$\w]+$/.test(k) ? k : JSON.stringify(k)));
without.add("agen above.prototype above.[Symbol.asyncDispose]");
// And the other way round: what Node 24 doesn't have yet.
for (const k of "fromBase64 fromHex prototype.setFromBase64 prototype.setFromHex prototype.toBase64 prototype.toHex".split(" ")) without.add("Uint8Array." + k);
const flags = d => (d.writable ? "w" : "-") + (d.enumerable ? "e" : "-") + (d.configurable ? "c" : "-");
const word = k => typeof k === "symbol" ? `[${String(k.description)}]` : /^[\w$]+$/.test(k) ? k : JSON.stringify(k);
function say(x) {
  if (typeof x === "function" || typeof x === "object" && x !== null) return seen.has(x) ? "is " + seen.get(x) : typeof x;
  if (typeof x === "symbol") return String(x);
  return typeof x + " " + (Object.is(x, -0) ? "-0" : typeof x === "string" ? JSON.stringify(x) : String(x));
}
function go(x, path) {
  if (seen.has(x)) return;
  seen.set(x, path);
  const up = Object.getPrototypeOf(x), later = [];
  lines.push(`${path}: ${typeof x} ${Object.prototype.toString.call(x)} above: ${up === null ? "null" : seen.get(up) || "something else"} ${Object.isExtensible(x)}`);
  for (const k of Reflect.ownKeys(x).sort((a, b) => word(a) < word(b) ? -1 : 1)) {
    const d = Reflect.getOwnPropertyDescriptor(x, k), at = `${path}.${word(k)}`;
    if (without.has(at)) continue;
    if ("value" in d) {
      lines.push(`  ${word(k)} ${flags(d)} ${say(d.value)}`);
      if (typeof d.value === "function" || typeof d.value === "object" && d.value !== null) later.push([d.value, at]);
    } else {
      lines.push(`  ${word(k)} ${flags(d)} get ${d.get ? `${d.get.name} ${d.get.length}` : "none"} set ${d.set ? `${d.set.name} ${d.set.length}` : "none"}`);
      if (d.get) later.push([d.get, at + " get"]);
      if (d.set) later.push([d.set, at + " set"]);
    }
  }
  for (const [y, at] of later) go(y, at);
  if (up !== null) go(up, path + " above");
}
const names = "Object Function Error AggregateError EvalError RangeError ReferenceError SyntaxError TypeError URIError Array String Number Boolean Symbol BigInt Math JSON Reflect Map Set WeakMap WeakSet RegExp Date Promise ArrayBuffer DataView Uint8Array Int8Array Uint16Array Int16Array Uint32Array Int32Array Float32Array Float64Array Uint8ClampedArray BigInt64Array BigUint64Array Proxy Iterator parseInt parseFloat isNaN isFinite encodeURIComponent decodeURIComponent encodeURI decodeURI NaN Infinity undefined globalThis".split(" ");
for (const k of names) {
  const d = Object.getOwnPropertyDescriptor(globalThis, k);
  if (!d) { console.log("there is no", k); continue; }
  lines.push(`global ${k} ${flags(d)} ${k === "globalThis" ? typeof d.value : say(d.value)}`);
  if (k !== "globalThis" && d.value !== null && (typeof d.value === "function" || typeof d.value === "object")) go(d.value, k);
}
const more = { gen: function* () {}, agen: async function* () {}, async: async function () {}, arrow: () => 1 };
for (const k in more) { go(Object.getPrototypeOf(more[k]), k + " above"); }
for (const [k, x] of [["array", [][Symbol.iterator]()], ["map", new Map().entries()], ["set", new Set().values()], ["string", ""[Symbol.iterator]()], ["regexp", "".matchAll(/a/g)], ["wrap", Iterator.from({ next() {} })], ["helper", [].values().map(x => x)]]) go(Object.getPrototypeOf(x), k + " iterator");
for (const l of lines) console.log(l);
console.log(lines.length, "lines");
