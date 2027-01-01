// Names that are not in a dictionary, next to those that are: written in the program, made while it runs, copied, dropped, put back.
function look(o) { return [o.alpha, o.beta, o.gamma, o.delta, o.epsilon, o.zeta, o.eta, o.theta].map(x => x === undefined ? '-' : x).join('') }
function make(n) { const o = {}; for (let i = 0; i < n; i++) o[['al', 'be', 'gam', 'del', 'epsi', 'ze', 'e', 'the'][i] + ['pha', 'ta', 'ma', 'ta', 'lon', 'ta', 'ta', 'ta'][i]] = i; return o }
for (let n = 0; n <= 8; n++) console.log(look(make(n)), 'alpha' in make(n), 'theta' in make(n));
const w = { alpha: 'a', gamma: 'g' };
const k = ['beta', 'x' + w.alpha, 'zeta'];
const d = {}; for (const n of ['alpha', 'theta']) d[n] = n[0];
console.log(look(d)); d.beta = 'B'; console.log(look(d)); delete d.alpha; console.log(look(d)); d.alpha = 'A'; console.log(look(d));
for (const n of k) d[n] = 1; console.log(look(d), Object.keys(d).join());
const c = { ...d, eta: 'E' }; console.log(look(c)); const e = { eta: 'E', ...d }; console.log(look(e)); const { beta, ...rest } = d; console.log(look(rest), beta);
const j = JSON.parse('[{"alpha":1,"beta":2},{"alpha":3,"beta":4},{"alpha":5,"gamma":6},{"theta":7}]'); for (const o of j) { o['n' + o.alpha] = 0; console.log(look(o)) }
// Many of them, so that the entries move and are found by hash.
const big = {}; for (let i = 0; i < 100; i++) { big['k' + i] = i; if (i % 40 === 7) big[['alpha', 'gamma', 'zeta'][i / 40 | 0]] = i } console.log(look(big), big.k99, big.k100);
for (let i = 0; i < 100; i++) delete big['k' + i]; console.log(look(big), Object.keys(big).join()); big.theta = 't'; console.log(look(big));
const nums = {}; nums[5] = 5; nums.alpha = 'a'; nums[1] = 1; nums['0'] = 0; console.log(look(nums), Object.keys(nums).join());
const fr = Object.fromEntries([['alpha', 1], ['e' + 'ta', 2]]); console.log(look(fr)); const as = Object.assign({}, d, { theta: 'T' }); console.log(look(as));
let s = ''; for (let i = 0; i < 2000; i++) { const o = { ['al' + 'pha' + (i % 3 ? '' : 's')]: i % 7, beta: 1 }; if (i % 5 === 0) o.zeta = 2; s = look(o) + s.slice(0, 40) } console.log(s);
