// Import reads skip the export getter's frame. Repeat each site until it
// specializes, then change what the binding or the receiver holds.
import assert from "node:assert";
import fs, {existsSync} from "node:fs";
import {syncBuiltinESMExports} from "node:module";
import {Readable} from "node:stream";
import Named, {bump, count, late, setLate} from "./counter.mjs";
import * as counter from "./counter.mjs";
import {seen} from "./first.mjs";
import {early, readFirst} from "./second.mjs";

const read = () => [count, counter.count, late, Named.id];
for (let i = 0; i < 40; i++) {
  if (i % 10 === 0) { bump(); setLate(i % 20 ? "text" : {i}); }
  assert.deepStrictEqual(read(), [i / 10 + 1 | 0, i / 10 + 1 | 0, i % 20 < 10 ? {i:i - i % 10} : "text", 7]);
}
assert.deepStrictEqual(early, Array(12).fill("ReferenceError"));
assert.strictEqual(seen, "first");
for (let i = 0; i < 20; i++) assert.strictEqual(readFirst(), "first");

// Long enough to spend the instruction budget at the read sites many times.
const start = count;
for (let i = 1; i <= 60000; i++) {
  if (i % 3 === 0) bump();
  if (count + counter.count !== 2 * (start + (i / 3 | 0))) assert.fail(`read ${count} at ${i}`);
}

const builtin = () => existsSync, original = existsSync;
for (let i = 0; i < 20; i++) builtin();
fs.existsSync = () => "patched";
assert.strictEqual(builtin(), original);
syncBuiltinESMExports();
assert.strictEqual(builtin()(), "patched");
fs.existsSync = original;
syncBuiltinESMExports();
assert.strictEqual(builtin(), original);

const site = value => value.count;
const accessor = {get count() { return this.own; }, own:5};
for (let i = 0; i < 6; i++) {
  for (const [value, expected] of [[counter,count],[counter,count],[{count:"data"},"data"],[accessor,5],[{},undefined],
    [new Proxy({count:"proxy"},{}),"proxy"],["text",undefined],[counter,count]]) assert.strictEqual(site(value), expected);
}
let one = "one", two = "two";
one += ""; two += "";
const swapped = {}, get = () => swapped.count;
for (const [getter, expected] of [[() => one,"one"],[() => two,"two"]]) {
  Object.defineProperty(swapped,"count",{get:getter,configurable:true});
  for (let i = 0; i < 12; i++) assert.strictEqual(get(), expected);
}

// The stream iterator answers a ready chunk without queueing the request.
const items = Readable.from([1,Promise.resolve(2),3])[Symbol.asyncIterator]();
assert.deepStrictEqual(await Promise.all([items.next(),items.next(),items.next(),items.next()]), [
  {value:1,done:false}, {value:2,done:false}, {value:3,done:false}, {value:undefined,done:true}]);
const collected = [];
await assert.rejects(async () => {
  for await (const item of Readable.from([1,Promise.reject(new Error("item")),3])) collected.push(item);
}, /item/);
assert.deepStrictEqual(collected, [1]);
console.log("ok");
