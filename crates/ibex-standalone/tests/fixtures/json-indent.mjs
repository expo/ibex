// An omitted value must leave no separator, key or indentation behind.
import assert from "node:assert/strict";
const f = () => {}, is = (value, expected, replacer, space = 1) => assert.equal(JSON.stringify(value, replacer, space), expected);
is({a: f}, "{}"); is({a: f, b: 1}, '{\n "b": 1\n}'); is({a: 1, b: f}, '{\n "a": 1\n}'); is({a: 1, b: f, c: 2}, '{\n "a": 1,\n "c": 2\n}');
is({a: {b: f}, c: [{d: f}, f]}, '{\n "a": {},\n "c": [\n  {},\n  null\n ]\n}');
is({a: 1, b: 2, c: {b: 3, a: 4}}, '{\n--"b": 2,\n--"a": 1\n}', ["b", "a"], "--");
is({a: 1, b: {a: 2, c: 3}}, '{"b":{"c":3}}', (k, v) => k === "a" ? undefined : v, 0);
is([[], {}, [[1]]], '[\n [],\n {},\n [\n  [\n   1\n  ]\n ]\n]');
is([{toJSON: k => typeof k + k}], '[\n "string0"\n]');
const loop = {ok: 1, in: {}}; loop.in.loop = loop;
assert.throws(() => JSON.stringify(loop, null, 1), TypeError);
assert.throws(() => JSON.stringify({a: 1, get b() { throw new RangeError("b"); }}, null, 1), RangeError);
console.log("ok");
