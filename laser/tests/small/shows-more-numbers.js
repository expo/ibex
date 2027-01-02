// formats of console.log with numbers and JSON that go wrong or say something else
{ // Big integers in objects, and -0
	console.log("%d", { valueOf() { return 5n; } });
	console.log("%d", Object(5n));
	console.log("%i", -0);
	console.log("%f", -0);
}
{ // What toJSON throws is only a circle if it is one
	try {
		console.log("%j", { toJSON() { throw new TypeError("Converting circular structure to JSON fake"); } });
	} catch (e) {
		console.log("threw:", e.name, e.message);
	}
	try {
		console.log("%j", { toJSON() { throw null; } });
	} catch (e) {
		console.log("null threw:", e.name);
	}
}
{ // The same with a longer message
	try {
		console.log("%j", { toJSON() { throw new TypeError("Converting circular structure to JSON fake"); } });
	} catch (e) {
		console.log("fake:", e.name, e.message);
	}
}
{ // Each number format with each kind of value
	const values = [0, -0, 1.5, -1.9, NaN, Infinity, 1e21, 5n, -5n, "", "a", "-0", "0x1f", "12px", " 7 ", "1n", true, null, undefined, Symbol("s"), {}, [], ["5"], [-0], Object(5n), Object(-0), Object("7"), Object(Symbol("o")), new Date(NaN), { valueOf() { return 3; } }, { valueOf() { return 3n; } }, { toString() { return "8.5"; } }, { [Symbol.toPrimitive]: () => 42 }, { valueOf() { throw new RangeError("mine"); } }];
	values.forEach((x, i) => { for (const f of ["%d", "%i", "%f"]) try { console.log(f, x, i); } catch (e) { console.log(f, i, "threw", e.name, e.message); } });
	const circ = {}; circ.me = circ; console.log("%j %j", circ, { toJSON() { return circ; } }); console.log("%j|%j|%j", undefined, () => 1, Symbol("s"));
}
