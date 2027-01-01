const away = b => b.transfer();
const t = (n, f) => { try { const x = f(); console.log(n, x === undefined ? "undefined" : x.length); } catch (e) { console.log(n, e.name); } };
const a = new Int32Array(4), c = new Int32Array(2), d = new Uint8Array(3);
c[0] = 5;
t("copy before", () => new Int32Array(a)); t("set before", () => c.set(a.subarray(0, 1))); t("other kind before", () => new Float64Array(a)); t("spread before", () => [...a]);
away(a.buffer);
t("copy", () => new Int32Array(a)); t("set", () => c.set(a)); t("other kind", () => new Float64Array(a)); t("spread", () => [...a]); t("from", () => Int32Array.from(a)); t("of list", () => new Int32Array([...d]));
t("set other", () => d.set(a)); t("slice", () => a.slice()); t("subarray", () => a.subarray(1)); t("list set", () => a.set([1])); t("set itself", () => a.set(c));
t("for", () => { for (const x of a) console.log(x); });
t("Array.from", () => Array.from(a)); t("concat", () => [].concat(a)); t("sort", () => a.sort()); t("length", () => a);
const many = [1]; t("push", () => { many.push(...[7, 8], ...a); }); console.log(many.join());
t("max", () => Math.max(...a)); t("set of", () => [...new Set(a)]); t("in a list", () => [1, ...[2, 3], ...a]); t("call", () => String.fromCharCode(...a)); t("destructure", () => { const [x] = a; return [x]; }); t("rest", () => { const [...x] = a; return x; });
t("fill", () => a.fill(1)); t("indexOf", () => { a.indexOf(1); }); t("join", () => a.join()); t("map", () => a.map(x => x)); t("filter", () => a.filter(x => x)); t("forEach", () => a.forEach(x => x)); t("reduce", () => a.reduce((x, y) => x + y, 0)); t("includes", () => { a.includes(1); }); t("reverse", () => a.reverse()); t("every", () => { a.every(x => x); }); t("find", () => a.find(x => x)); t("at", () => a.at(0)); t("keys", () => [...a.keys()]); t("entries", () => [...a.entries()]); t("lastIndexOf", () => { a.lastIndexOf(1); });
t("view", () => { new DataView(a.buffer); }); t("buffer slice", () => { a.buffer.slice(1); }); t("on the buffer", () => new Uint8Array(a.buffer));
const mixed = [[1, 2], a, new Float64Array([4])]; for (const l of mixed) { t("mixed spread", () => [...l]); t("mixed max", () => Math.max(...l)); t("mixed pattern", () => { const [p, q] = l; return [p, q]; }); t("mixed new", () => new Uint8Array(l)); }
const none = new Uint8Array(0); t("empty", () => [...none]); t("empty max", () => { Math.max(...none); }); t("empty slice", () => none.slice()); t("empty pattern", () => { const [p] = none; return [p]; }); t("empty copy", () => new Uint8Array(none)); t("empty part", () => new Uint8Array(c.buffer, 8, 0).slice()); t("empty set", () => c.set(none)); const no = []; t("empty list", () => [...no]);
