// what `console` and `process` keep is not to be found or removed by a program. Ends itself
{ // Labels
	console.log(console["\x01counts"] === undefined);
	delete console["\x01counts"];
	console.count("a");
}
{ // Others under strange names
	const strange = () => Reflect.ownKeys(console).filter((k) => typeof k === "string" && k.charCodeAt(0) < 32); console.log(strange().length); console.time("t"); console.count(); for (const k of strange()) delete console[k]; console.count(); console.countReset(); console.count();
}
{ // `exit` doesn't ask what the program calls `process`
	let junk = 0;
	const work = () => { let l = []; for (let i = 0; i < 80; i++) l.push({ i, s: "x" + i, t: [i, i, i, i] }); junk += l.length; l = null; for (let i = 0; i < 80; i++) junk += ("y".repeat(100 + i)).length > 5000; };
	const alone = (f) => { work(); const x = f(); work(); return x; };
	const big = () => { const o = {}; for (let i = 0; i < 30; i++) o["k" + i] = "v" + i; return o; };
	const orig = process;
	globalThis.process = {
		get exitCode() {
			return alone(() => ({
				...big(),
				get constructor() { return { get name() { work(); work(); return 5; } }; }
			}));
		}
	};
	try { orig.exit(); } catch (e) { console.log("caught:", e.name, e.message); }
	console.log("done", junk > 0);
}
