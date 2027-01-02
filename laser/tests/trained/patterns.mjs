// The same expressions on other texts: with units above 255 where there were bytes, with nothing to find, from a later place, and made again at run time.
const lines = ['zeta=9; Ж=1; x=00012', 'delta =\t7;', '=5', '', 'ß=1;ÿ=2', 'a=1;'.repeat(50), '\ud835\udd4f=3; q=4', 'ſ=1; K=2'];
const pair = /(\w+)\s*=\s*(\d+)/g, word = /[a-z]+/i, wide = /\p{L}+/u, only = /^zeta/;
for (const l of lines) {
  console.log([...l.matchAll(pair)].map(m => m[1] + ':' + m[2] + '@' + m.index).join(' ').slice(0, 80), word.exec(l)?.[0], wide.exec(l)?.index, only.test(l));
  console.log(l.replace(/;/g, ',').split(/, ?/).length, new RegExp(pair.source, 'gi').test(l), new RegExp('[a-z]+', 'iu').exec(l)?.[0]);
}
pair.lastIndex = 5; console.log(pair.exec(lines[0])?.[0], pair.lastIndex);
