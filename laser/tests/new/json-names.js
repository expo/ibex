// Objects from JSON.parse that are copied, listed and read by name, and the prototype of classes in compiled code.
const page = (n) => JSON.stringify({ n, items: Array.from({ length: 6 }, (_, i) => ({ id: "p" + (n * 6 + i), by: { name: "u" + i, pic: i % 2 ? "x" + i : null }, tags: ["a", "b"].slice(i % 3), likes: i })), next: n < 3 ? n + 1 : null });
const key = (p, i) => p.id + ":" + i;
const reduce = (s, a) => {
  switch (a.type) {
    case "page": return { ...s, posts: [...s.posts, ...a.page.items], next: a.page.next };
    case "like": return { ...s, posts: s.posts.map((p) => p.id === a.id ? { ...p, liked: !p.liked, likes: p.likes + (p.liked ? -1 : 1) } : p) };
  }
};
let out = "";
for (let r = 0; r < 60; r++) {
  let s = { posts: [], next: 0 };
  while (s.next !== null) s = reduce(s, { type: "page", page: JSON.parse(page(s.next)) });
  for (let k = 0; k < 9; k++) s = reduce(s, { type: "like", id: "p" + (k * 5 + r) % 24 });
  out = s.posts.map((p, i) => key(p, i) + p.likes + (p.liked ? "!" : "") + p.by.name + (p.by.pic ?? "-") + p.tags.length + Object.keys(p).join()).join("\n");
}
console.log(out);
const deep = JSON.parse('{"a":[[1,{"b":[{"c":2}]}],null,"x"],"d":{"e":{}}}', (k, v) => k === "c" ? { was: v } : v);
console.log(JSON.stringify(deep), deep.a[0][1].b[0].c.was);
class Base { hi() { return "base"; } } class Sub extends Base { hi() { return "sub " + super.hi(); } get x() { return 4; } }
class Pure extends Base { } Pure.prototype.isPure = true;
const kinds = [Base, Sub, Pure]; let n = 0;
for (let i = 0; i < 900; i++) { const C = kinds[i % 3], p = C.prototype; if (p && p.isPure) n++; if (p.constructor === C) n += 10; if (Object.getPrototypeOf(new C) === p) n += 100; if ("hi" in p) n += 1000; }
console.log(n, Object.getOwnPropertyNames(Sub.prototype).join(), Sub.prototype.x, Pure.prototype.hi(), Object.keys(Pure.prototype).join());
try { Base.prototype = {}; } catch (e) { console.log(e.name); }
Base.prototype.hi = () => "new"; console.log(new Sub().hi(), new Pure().hi());
