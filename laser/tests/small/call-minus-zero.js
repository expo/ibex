// Zero with a sign in an object that is passed on by call().
const o = { h: -0, f: null }; const f = (x) => { console.log(Object.is(x.h, -0), 1 / x.h, x) }; f.call(null, o); console.log(o.f);
