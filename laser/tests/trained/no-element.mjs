// An element that isn't there, in a comparison and in a sum.
const M = 1;
const pick = (l, p) => l.filter(x => x > [1000, 5][p]);
const some = i => [1, 2][i];
const sum = (l, i) => l.reduce((a, b) => a * b, 1.5) + some(i);
for (let r = 0; r < 12; r++) {
  const odd = M && r % 3 === 2;
  console.log(pick([-7, 1000, -7, 65536, 3, 255], odd ? -7 : 1), sum([1, 2, 3], odd ? undefined : 1), sum([], odd ? 9 : 0));
}
