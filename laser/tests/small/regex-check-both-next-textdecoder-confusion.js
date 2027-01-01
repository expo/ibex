// RegExp String Iterator's next() checks only G_OTHER + G_ARR of length 4, colliding with TextDecoder!
// With String.prototype.exec defined, next.call(td) runs String.prototype.exec on td's internal encoding string ("utf-8") and corrupts td.encoding to undefined!
String.prototype.exec = function (s) { return ["hijacked", String(this), s]; };
const td = new TextDecoder();
const next = Object.getPrototypeOf("a".matchAll(/a/g)).next;
try {
  console.log("ok:", JSON.stringify(next.call(td)), td.encoding);
} catch (e) {
  console.log(e.name, td.encoding);
}
