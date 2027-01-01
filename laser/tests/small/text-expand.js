// Values at the C expand boundary that have no other path from JS.
let counter = 0;
function work() {
  let a = [];
  for (let i = 0; i < 12; i++) a.push(["garbage" + (++counter), i]);
  return a[11][0];
}
function fresh(t) { return (t + work()).slice(0, t.length); }
function convert(t) { return {toString(){return fresh(t);}}; }
let rx = /z/;
rx.exec = function () {
  return {
    length: 4, index: 2,
    get 0() { return convert("outside"); },
    get 1() { return convert("capture A"); },
    2: undefined,
    get 3() { return convert("capture B"); },
    get groups() {
      return {get one() { work(); return convert("ONE"); },
        get two() { work(); return convert("TWO"); },
        get boom() { work(); throw "abrupt"; }};
    }
  };
};
for (let i = 0; i < 5; i++) {
  let text = convert("0123456789abcdef");
  let subst = convert("a$<one>b$& $01 $2 $03 $1 $<two> $<missing> $` $' $<one> $& $3 $<two>!");
  console.log(RegExp.prototype[Symbol.replace].call(rx, text, subst));
  try { String.prototype.replace.call(text, rx, convert("start$<one>$<boom>")); }
  catch (e) { console.log(e); }
}
for (let s of ["$0", "$00", "$01", "$02$10", "$11$12$99", "$1$$", "$<foo", "$<>", "$<foo$&>", "$<x>$&$'$$$`"]) {
  console.log("abc".replace(/(?<x>a)(b)/, s), "abc".replace(/(a)(b)/, s), "abc".replace("ab", s));
}
console.log("abcdefghijk".replace(/(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)/, "$0$1$10$11$12$011$99"));
