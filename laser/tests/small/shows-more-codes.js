// Ends with 5
// The code that a program ends with, and what process says to wrong ones. Ends itself in between
{ // No safe integers
	for (const x of [9007199254740992, -9007199254740992, 1e30, "1e30"]) {
		try { process.exit(x); console.log("no throw", x); } catch (e) { console.log(x, e.name); }
	}
}
{ // A buffer that is gone is refused
	const b = new ArrayBuffer(4);
	const u = new Uint8Array(b);
	const dv = new DataView(b);
	b.transfer();
	try { process.stdout.write(u); console.log("ta ok"); } catch (e) { console.log("ta threw:", e.name); }
	try { process.stdout.write(dv); console.log("dv ok"); } catch (e) { console.log("dv threw:", e.name); }
}
{ // process.hrtime with a revoked proxy
	const rev = Proxy.revocable([0, 0], {});
	rev.revoke();
	try { process.hrtime(rev.proxy); } catch (e) { console.log(e.name, e.message); }
}
{ // exitCode is checked when it is set
	const p = process, t = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, "threw", e.name, e.message); } };
	for (const x of [1, "2", 1.5, NaN, "x", "", " 3", null, undefined, true, {}, 5n, 2 ** 32 + 7, 2 ** 53, -1, "-1", "0x10", Symbol("s")]) t(typeof x + " " + String(x), () => { p.exitCode = x; return p.exitCode; });
	for (const x of [1.5, "x", "", true, {}, 5n, 2 ** 53, Symbol("s"), [1]]) t(typeof x + " " + String(x), () => p.exit(x));
	t("time", () => p.hrtime(5)); t("time", () => p.hrtime([1])); t("time", () => p.hrtime([1n, 2])); t("time", () => p.hrtime([0, 0]).length); console.log(Object.keys(p).includes("exitCode"), "exitCode" in p);
}
{ // It counts what `process` was, and not what the program calls so now
	const exit = process.exit; process.exitCode = 2 ** 32 + 5; globalThis.process = { exitCode: 7 }; exit();
}
