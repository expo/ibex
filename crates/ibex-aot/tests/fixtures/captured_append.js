function makeSink() {
  let text = "";
  return {
    push(chunk) { if (chunk !== null) text += chunk; return true; },
    read() { return text; }
  };
}
function flush(sink, values) {
  let i = 0;
  for (; i < values.length - 1; i++) sink.push(values[i]);
  if (i < values.length) sink.push(values[i]);
}
const sink = makeSink(), values = ["a", "", "β", "d", "e", null];
flush(sink, values);
const alternate = makeSink();
flush(alternate, values);
let observed = "";
const mixed = ["x", { toString() { observed += sink.read(); return "y"; } }, "z"];
flush(sink, mixed);
const lookup = { get push() { observed += "!"; return sink.push; } };
flush(lookup, ["1", "2", "3"]);
const sparse = ["a", , "c"];
Object.defineProperty(sparse, "1", { get() { return sink.read().length; } });
flush(sink, sparse);
function verifyPrefix(prefix, suffix) {
  const dst = makeSink();
  flush(dst, [prefix, "a", "b", "c", "d", "e", "f", "g"]);
  const old = dst.read();
  let seen = "";
  const stop = { toString() { seen = dst.read(); return "!"; } };
  flush(dst, ["0", "", "1", suffix, stop, "2", "3"]);
  if (old !== prefix + "abcdefg" || seen !== old + "01" + suffix ||
      dst.read() !== seen + "!23") throw Error("wrong append prefix");
}
verifyPrefix("x".repeat(3000), "z");
verifyPrefix("α".repeat(3000), "β");
verifyPrefix("x".repeat(3000), "β");
function verifyRun(middle, initial) {
  const dst = makeSink();
  flush(dst, [initial]);
  const before = dst.read();
  const chunks = [];
  let expected = before;
  for (let i=0; i<175; ++i) {
    const piece = i === 36 ? middle : i % 9 === 0 ? "" : "aé".repeat(54);
    chunks.push(piece);
    expected += piece;
  }
  let seen = "";
  chunks.push({toString() { seen = dst.read(); return "+"; }}, "end");
  flush(dst, chunks);
  if (before !== initial || seen !== expected || dst.read() !== expected + "+end")
    throw Error("wrong mixed-width run");
}
verifyRun("last", "first");
verifyRun("β\ud800", "prefix");
verifyRun("narrow", "宽");
function checkBoundary(size) {
  const dst = makeSink();
  const a = "é".repeat(size);
  flush(dst, ["", a, "1", "23", "4567", "89abcdef", "", "a", "β", "c"]);
  if (dst.read() !== a + "123456789abcdefaβc") throw Error("wrong byte cursor");
}
checkBoundary(16336);
checkBoundary(16337);
console.log(sink.read() + "|" + alternate.read() + "|" + observed);
