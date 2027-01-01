const X = (r, s) => { let o = []; for (let i = 0; i < 25; i++) { r.lastIndex = 0; const m = r.exec(s); if (i == 24) o = m && [m.index, ...m]; } console.log(String(r), JSON.stringify(s), JSON.stringify(o)); };
X(/^(?:foo|bar|bazaar|else|for)$/, 'bazaar'); X(/^(?:foo|bar|bazaar|else|for)$/, 'bazaa');
X(/(?:abc|abd|x|y|[0-9]+)z/, 'qqabdz'); X(/a*?b/, 'aaab'); X(/(a|ab)(c|bcd)(d*)/, 'abcd'); X(/(?!x)\w+/, 'xab'); X(/(?=[a-f])\w/, 'zzc');
X(/"(?:[^"\\]|\\.)*"/, 'say "he\\"llo" x'); X(/<!--[\s\S]*?-->/, 'a<!-- b - -- c -->d'); X(/[\u0400-\u04ff]+|z/, 'aaz'); X(/(?<=a)b/, 'cbab'); X(/(?<!a)b/, 'abcb');
X(/(я)|a/, 'bab'); X(/(я)|[ab]|(€)/, 'xb'); X(/^(?:(я)|if|in)$/, 'in'); X(/\s*$/, 'abc   '); X(/a*$/m, 'baa\nb'); X(/(?:a|b|c|d|e)+?f/, 'xabcdef');
// Functions for what is found: all lengths, wide texts, things that aren't texts, changes while it runs, errors.
const P = (...a) => console.log(...a.map(x => JSON.stringify(x)));
const esc = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }, html = s => s.replace(/[&<>"]/g, c => esc[c]);
for (let i = 0; i < 30; i++) html('a<b>&"c"' + i); P(html('a<b>&"c"'), html(''), html('<'), html('abc'), html('<'.repeat(100)).length, html('x'.repeat(50) + '&'));
P('aXbXc'.replace(/X/g, () => ''), 'X'.replace(/X/g, () => ''), 'aX'.replace(/X/g, () => ''), 'XXXa'.replace(/X/g, () => ''), 'XX'.replace(/X/, () => ''), 'ab'.replace(/b/g, () => 'я'), 'ab'.replace(/a/g, () => 'я'), 'aba'.replace(/a/g, (m, i) => i ? 'é' : 'я€'));
P('a1b22'.replace(/\d+/g, m => m * 2), 'a1b'.replace(/\d/g, () => undefined), 'a1b'.replace(/\d/g, () => null), 'a1b'.replace(/\d/g, () => ({ toString: () => 'T' })), 'a1b'.replace(/\d/g, () => [1, [2]]), 'abc'.replace(/(?:)/g, (m, i, s) => i + s), 'é1'.replace(/1/g, (m, i, s) => s + i));
const r = /b/g; r.lastIndex = 2; P('abcb'.replace(r, function (m, i, s) { r.lastIndex = 1; return [this === undefined, arguments.length, i, s, 'xbx'.replace(r, () => 'q')].join(); }), r.lastIndex);
try { 'abab'.replace(/b/g, (m, i) => { if (i > 1) throw new Error('at ' + i); return 'c'; }); } catch (e) { P(e.message); }
try { 'abab'.replace(/b/g, () => Symbol()); } catch (e) { P(e instanceof TypeError); }
let n = 0; const big = 'ab'.repeat(5000).replace(/b/g, m => { n++; return 'c' + n; }); P(n, big.length, big.slice(-12));
const st = /b/y; P('bab'.replace(st, () => 'c'), st.lastIndex, 'abb'.replace(st, () => 'c'), 'x-y-z'.replace(/-/, () => '+'), 'a.b'.replace(/\./g, () => '$&$1'));
const T = r => { const o = []; for (const s of ['if', 'in', 'x', '', 'function', 'functio', 'implements!', 'instanceof', 'é', 'я', 'in\n']) o.push(r.test(s)); return o; };
for (let i = 0; i < 25; i++) { T(/^(?:if|in|function|instanceof|é)$/); T(/^(?:if|in|function|instanceof|é)\b/); }
P(T(/^(?:if|in|function|instanceof|é)$/), T(/^(?:if|in|function|instanceof|é)\b/), T(/^(?:if|in|function|instanceof|é|)$/m));
const g = /a/g; P(g.test('aa'), g.lastIndex, g.test('aa'), g.test('aa'), g.lastIndex); const w = /a/; w.lastIndex = 5; P(w.test('a'), w.lastIndex); w.lastIndex = { valueOf() { n = -1; return 0; } }; P(w.test('a'), n);
class R extends RegExp { exec(s) { return super.exec(s + 'a'); } } P(new R('a$').test('b'), /q/.test({ toString: () => 'q' }), /undefined/.test());
