// Excise, replace and truncate. Hash the full messages including NULs and code units.
let sum = 0, bad = 0, good = 0;
function check(s) {
  let out;
  try { out = '=' + JSON.stringify(JSON.parse(s)); good++; }
  catch (e) { out = e.name + ' ' + e.message; bad++; }
  for (let i = 0; i < out.length; i++) sum = (Math.imul(31, sum) + out.charCodeAt(i)) >>> 0;
}
for (const s of [' {\r\n "a": [true,false,null, -24.87e+2], "b": {"c":"\\u0061\\t\\/"} } ',
  '["日本😃", 0.1, {"\\\\":"\\""}]', '"\\uD800\\udc00"', '[ 1, 2, 3, 4, 5, 6 ]', 'false']) {
  for (let i = 0; i <= s.length; i++) {
    check(s.slice(0, i));
    for (const c of ['', 'x', '-', '2', '\r', '"', '\\', '\0', '漢']) check(s.slice(0, i) + c + s.slice(i+1));
  }
  console.log(good, bad, sum);
}
for (const s of ['undefined', 'Infinity', 'NaN', '[object Object]', '         x01234567890', '          x0123456789', '           x012345678', '[-01]', 'null true', 't4', 'n"', 'n-']) check(s);
console.log(good, bad, sum);
