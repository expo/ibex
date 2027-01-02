// Objects whose names only the running program knows: nobody has these names but the forms of the objects, and nobody has the prototypes of some forms but the forms themselves.
// Everything is asked for again after a lot of others were made.
const litter = n => { let l = []; for (let i = 0; i < n; i++) l.push({ i, t: "t" + i, u: [i, i + 0.5] }, "text " + i * 7); return l.length; };
const word = (a, i) => a + i.toString(36) + "\u00e9".repeat(i % 3);

// ---- from JSON
const texts = []; for (let i = 0; i < 6; i++) texts.push(() => `[${[1, 2, 3].map(k => `{"${word("first", i)}":${k},"${word("second", i)}":"${word("v", k)}","${word("third", i)}":[{"${word("in", i)}":${k * i}}]}`).join()}]`);
const parsed = texts.map(t => JSON.parse(t()));
litter(500);
console.log(parsed.map(l => l.map(o => Object.keys(o).join("/") + JSON.stringify(o)).join()).join("\n"));
litter(500);
for (const l of parsed) for (const o of l) { let s = ""; for (const k in o) s += k + "=" + (typeof o[k] === "object" ? Object.keys(o[k][0]) : o[k]) + ";"; console.log(s, Object.entries(o).length); }
// the same names again, and once more with one of them gone
const again = texts.map(t => JSON.parse(t())); litter(300);
console.log(again.every((l, i) => l.every((o, k) => JSON.stringify(o) === JSON.stringify(parsed[i][k]) && Object.keys(o).every(n => n in parsed[i][k]))));
for (const l of again) delete l[1][Object.keys(l[1])[1]]; litter(300);
console.log(again.map(l => Object.keys(l[1]).join()).join());

// The first object with some names is a dictionary, which has the names itself. All others have a form, and if the first one goes, that alone has them.
const later = texts.map((t, i) => JSON.parse(t().replaceAll("first", "la" + i).replaceAll("second", "lb" + i)).slice(1)); litter(500);
console.log(later.map(l => l.map(o => Object.keys(o).join("/") + JSON.stringify(o)).join()).join("\n"));
for (const l of later) l.pop(); litter(500); console.log(later.map((l, i) => Object.keys(l[0]).join() + l[0][word("la" + i, i)]).join("|"));

// Many of them, as a name that is lost can only be seen once everything around it is gone, too.
const table = i => JSON.parse(`[${[1, 2, 3].map(k => `{"qa${i}":${k},"qb${i}":${k},"qc${i}":${k}}`).join()}]`).slice(1), tables = [];
for (let i = 0; i < 60; i++) tables.push(table(i));
litter(500); console.log(tables.map(x => x.map(o => Object.keys(o).join("/") + JSON.stringify(o)).join()).join("\n"));
for (const x of tables) x.pop(); litter(500); console.log(tables.map(x => Object.keys(x[0]).join()).join("|"));

// ---- names that are made one at a time
function grown(n, seed) { const o = {}; for (let i = 0; i < n; i++) o[word(seed, i)] = i; return o; }
const many = []; for (let i = 0; i < 12; i++) { many.push(grown(3 + i % 4, "g" + i % 5)); litter(40); }
console.log(many.map(o => JSON.stringify(o)).join("\n"));
const copies = many.map(o => ({ ...o, last: 1 })); litter(300); console.log(copies.map(o => Object.keys(o).join()).join("|"));
for (let i = 0; i < 12; i++) many[i] = null; litter(300);
console.log(copies.map(o => Object.keys(o).length).join(), JSON.stringify(grown(4, "g3")), copies.some(o => word("g3", 3) in o));

// ---- prototypes that go away with all objects that had them, and others in the same place
function kind(k) { const p = { name: "proto " + k, get twice() { return this.x * 2; }, ["only" + k]: k }; return x => { const o = Object.create(p); o.x = x; o.y = k; return o; }; }
let log = "";
for (let round = 0; round < 40; round++) {
  const mk = kind(round), a = mk(round), b = mk(round + 1); if (round % 3 === 0) litter(30);
  log += a.name + a.twice + b["only" + round] + ("only" + (round - 1) in a) + Object.keys(b) + ";";
}
console.log(log);
const local = i => { class L { x = i; #p = "private " + i; get p() { return this.#p; } static s = "s" + i; } return new L(); };
const locals = []; for (let i = 0; i < 20; i++) { const o = local(i); if (i % 4 === 0) locals.push(o); if (i % 5 === 0) litter(60); }
litter(300); console.log(locals.map(o => o.x + o.p + o.constructor.s + o.constructor.name).join());
