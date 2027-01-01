// Ends with 16
// Exit codes: what process.exit takes, and what it says of the rest.
for (const x of ["1.5", "x", "", NaN, Infinity, true, 5n, {}, [], () => {}, Symbol("s"), "Infinity"]) try { process.exit(x); } catch (e) { console.log(e.name, e.message); }
process.exitCode = 300; setTimeout(() => { process.exitCode = " 0x10 "; }, 0);
