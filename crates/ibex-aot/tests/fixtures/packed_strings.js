function four(a) { return a.push("0", "1", "2", "3"); }
function five(a, value) { return a.push("a", "b", "c", value(), "e"); }
function eight(a) { return a.push("0","1","2","3","4","5","6","7"); }
function d() { return "d"; }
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
const rows = ["seed"];
let total = 0;
for (let i = 0; i < 96; ++i) total += four(rows) + five(rows, d) + eight(rows);
const sink = makeSink();
flush(sink, rows);
const before = sink.read();
rows.push("β");
flush(sink, rows);
flush(sink, rows);
let log = total + "|" + rows.length + "|" + before.length + before.slice(-8) +
  "|" + sink.read().length + sink.read().slice(-2);
const segmented = makeSink();
Object.defineProperty(rows, "707", { get() {
  log += "|" + segmented.read().length;
  return "x";
}});
flush(segmented, rows);
log += "|" + segmented.read().slice(710, 713);
rows[911] = { toString() { log += "|" + segmented.read().length; throw "stop"; } };
try { flush(segmented, rows); } catch (error) { log += error; }
const renamed = ["s"];
function change() { renamed.push = () => 77; return "D"; }
log += "|" + five(renamed, change) + renamed.join("") + five(renamed, d);
const bound = ["s"], recipient = ["r"];
bound.push = Array.prototype.push.bind(recipient);
log += "|" + five(bound, d) + bound.length + recipient.join("");
const onEmpty = ["s"];
function sealReceiver() { Object.seal(onEmpty); return "d"; }
try { five(onEmpty, sealReceiver); } catch (e) { log += "|" + onEmpty.length; }
const partial = new Proxy(["s"], {
  set(target, key, value) {
    if (key === "3") throw "partial";
    target[key] = value;
    return true;
  }
});
try { five(partial, d); } catch (e) { log += "|" + e + partial.length + partial[2]; }
const readonly = ["s"];
Object.defineProperty(readonly, "length", { writable: false });
for (const target of [readonly, Object.seal(["s"]), Object.freeze(["s"]), Object.preventExtensions(["s"])]) {
  try { five(target, d); } catch (e) { log += "|" + target.length; }
}
const observed = ["s"];
const proto = Object.create(Array.prototype);
Object.defineProperty(proto, "2", { set(v) { log += "|" + v + this.length; } });
Object.setPrototypeOf(observed, proto);
const last = five(observed, d);
log += "|" + last + ":" + observed[5];
const destination = makeSink();
const input = ["1","2","3","4"];
Object.defineProperty(input, "1", { get() {
  destination.push = part => { log += part; return part; };
  return "b";
}});
flush(destination, input);
console.log(log + "|" + destination.read());
