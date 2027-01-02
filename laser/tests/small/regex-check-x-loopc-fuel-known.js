// Test KNOWN.md expressions to confirm R_LOOPC fuel fallthrough causes them.
const r1 = /(?s:(?m:\w?)+|é)*([😀-😅]{0,2}?)+?(?!(\.{2}\d*ſ{2,4}|)\1{2,4})/gisu;
const r2 = /b??(\d{2,4}|){2}(?:[😀a]\W{2,4}(é{1,}|[^\n])+?){0,3}/iv;
let bad1 = 0, bad2 = 0;
for (let i = 0; i < 6000; i++) {
  r1.lastIndex = 0;
  if (r1.exec("aaaabaaba") !== null) bad1++;
  const m = r2.exec("aaababb");
  if (!m || m[0] !== "" || m[1] !== "") bad2++;
  // Burn ~40 fuel per iteration so we cross PORTION=262144 multiple times without slowing Node.
  let s = 0;
  for (let j = 0; j < 40; j++) s += j;
}
console.log(bad1, bad2);
