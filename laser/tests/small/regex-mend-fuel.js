// Fuel comes in portions. If one ends in a loop with a counter, there is more, and nothing has failed.
const r = new RegExp("^(?:ab?){1000}$"), t = "ab".repeat(1000); let n = 0;
for (let i = 0; i < 1500; i++) if (r.test(t)) n++;
console.log(n);
// Portions are tiny from when there is much to collect until a loop of the program goes on. All of these are found before that.
console.log(("x" + "ab".repeat(9)).repeat(60000).split(new RegExp("(?:ab?){1,70}x")).filter(x => x !== "").length);
