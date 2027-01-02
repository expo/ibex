function frac(l) { l[0] = 1.5; }
const a0 = [0, 5, 10];
const b0 = [0, 5, 10];
frac(b0);
if (false) frac(a0);
function minus(l) { l[0] = -0; }
const a1 = [0, 5, 10];
const b1 = [0, 5, 10];
minus(b1);
if (false) minus(a1);
function nan(l) { l[0] = NaN; }
const a2 = [0, 5, 10];
const b2 = [0, 5, 10];
nan(b2);
if (false) nan(a2);
function far(l) { l[0] = 1e12; }
const a3 = [0, 5, 10];
const b3 = [0, 5, 10];
far(b3);
if (false) far(a3);
function near(l) { l[0] = 11; }
const a4 = [0, 5, 10];
const b4 = [0, 5, 10];
near(b4);
if (false) near(a4);
function fill(l) { l[2] = 0.5; }
const a5 = [0, 5, 10];
const b5 = [0, 5, 10];
fill(b5);
if (false) fill(a5);
function push(l) { l.push(2.5); }
const a6 = [0, 5, 10];
const b6 = [0, 5, 10];
push(b6);
if (false) push(a6);
const show = l => l.map(x => Object.is(x, -0) ? '-0' : String(x)).join();
console.log(show(a0), show(b0), show(a1), show(b1), show(a2), show(b2), show(a3), show(b3), show(a4), show(b4), show(a5), show(b5), show(a6), show(b6));
