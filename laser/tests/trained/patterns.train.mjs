// patterns: g i u - g -
const lines = ['alpha=1; beta=22', 'gamma = 333', 'Δέλτα=4', 'none'];
const pair = /(\w+)\s*=\s*(\d+)/g, word = /[a-z]+/i, wide = /\p{L}+/u, only = /^zeta/;
let n = 0;
for (let i = 0; i < 400; i++) for (const l of lines) {
  for (const m of l.matchAll(pair)) n += m[1].length * +m[2];
  n += word.exec(l)?.[0].length ?? 0; n += wide.exec(l)?.[0].length ?? 0; if (only.test(l)) n++;
  n += l.replace(/;/g, ',').split(/, ?/).length;
}
console.log(n);
