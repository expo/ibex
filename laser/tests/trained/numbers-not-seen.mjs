// Lists that had only whole numbers in the training run get a constant that is none of those: a fraction, -0, NaN, something far away
function frac(l) { l[0] = 1.5; }
const a0 = [0, 5, 10];
const b0 = [0, 5, 10];
frac(b0);
if (true) frac(a0);
function minus(l) { l[0] = -0; }
const a1 = [0, 5, 10];
const b1 = [0, 5, 10];
minus(b1);
if (true) minus(a1);
function nan(l) { l[0] = NaN; }
const a2 = [0, 5, 10];
const b2 = [0, 5, 10];
nan(b2);
if (true) nan(a2);
function far(l) { l[0] = 1e12; }
const a3 = [0, 5, 10];
const b3 = [0, 5, 10];
far(b3);
if (true) far(a3);
function near(l) { l[0] = 11; }
const a4 = [0, 5, 10];
const b4 = [0, 5, 10];
near(b4);
if (true) near(a4);
function fill(l) { l[2] = 0.5; }
const a5 = [0, 5, 10];
const b5 = [0, 5, 10];
fill(b5);
if (true) fill(a5);
function push(l) { l.push(2.5); }
const a6 = [0, 5, 10];
const b6 = [0, 5, 10];
push(b6);
if (true) push(a6);
const show = l => l.map(x => Object.is(x, -0) ? '-0' : String(x)).join();
console.log(show(a0), show(b0), show(a1), show(b1), show(a2), show(b2), show(a3), show(b3), show(a4), show(b4), show(a5), show(b5), show(a6), show(b6));
