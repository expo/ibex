// Ends with 7
// process.exit in the middle of what is shown
console.log("one"); process.stdout.write("no line end"); const o = { toString() { process.exit("7"); } }; console.log("%s", { a: 1 }, 5); console.count(o); console.log("never");
