// console.table with columns, proxies and iterators of the program
{ // A column that is chosen twice
	let n = 0;
	const row = { get a() { return n++ === 0 ? "VERY LONG STRING HERE" : "x"; } };
	console.table([row], ["a", "a"]);
}
{ // A Map without an iterator
	const m = new Map([[1, 2]]);
	m[Symbol.iterator] = undefined;
	try { console.table(m); console.log("ok"); } catch (e) { console.log("threw:", e.name, e.message); }
}
{ // Revoked proxies
	const rev = Proxy.revocable({ a: 1, b: 2, c: 3 }, {});
	rev.revoke();
	try { console.table([{ x: rev.proxy }]); console.log("no throw cell"); } catch (e) { console.log("cell:", e.name, e.message); }
	try { console.table([1], rev.proxy); console.log("no throw props"); } catch (e) { console.log("props:", e.name, e.message); }
}
{ // The chosen columns are gone through again for each row
	let called = 0;
	const only = ["a"];
	only[Symbol.iterator] = function* () { called++; yield "a"; };
	console.table([], only);
	console.log("after empty:", called);
	const live = ["a"];
	console.table({ get r0() { live.push("b"); return { a: 1, b: 2 }; } }, live);
}
{ // Maps and Sets that go through themselves
	class Sorted extends Set { *[Symbol.iterator]() { yield* [...super.values()].sort(); } } class Back extends Map { *[Symbol.iterator]() { yield* [...super.entries()].reverse(); } }
	console.table(new Sorted(["c", "a", "b"])); console.table(new Back([[1, 2], [3, { a: 1 }]])); console.table(new Map([[1, 2]])[Symbol.iterator]()); console.table([[new Sorted([2, 1])]]);
}
{ // Columns of all kinds
	const rows = [{ a: 1, b: "日本", 1: 2 }, [5, 6], "text", null, { a: { b: 1 } }];
	for (const c of [["a"], ["b", "a"], [1], ["1", 1], ["a", "nobody"], [], [null], [undefined, "a"], [Symbol.iterator, "a"], ["(index)"], ["Values"], new Proxy(["a"], {}), Object.setPrototypeOf(["a"], null), { 0: "a", length: 1 }, new Set(["a"]), "a", 5, null, undefined]) try { console.table(rows, c); } catch (e) { console.log("threw", e.name, e.message); }
}
