// R_LOOPC falls through to backtracking when fuel < 0 instead of refueling and continuing.
// Using new RegExp so compiled mode also runs the Laser S matcher (re_write.h doesn't AOT-compile dynamic regexes).
const r = new RegExp("^(?:a|){2}$");
let fail = 0;
for (let i = 0; i < 300000; i++) if (!r.test("aa")) fail++;
console.log(fail);
