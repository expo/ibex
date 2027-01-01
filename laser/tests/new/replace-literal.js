// replace() with an expression that is written down in place, for values whose kind is not known.
function escape(key) { const t = { '=': '=0', ':': '=2' }; return '$' + key.replace(/[=:]/g, m => t[m]) }
const keys = ['item-1', 'a=b', 'x:y:z', '', 'ünï=c', '日本:語', '='.repeat(20)]; let n = 0;
for (let i = 0; i < 3000; i++) n += escape(keys[i % keys.length]).length; console.log(n, keys.map(escape).join('|'));
const odd = [{ replace(a, b) { return a.source + a.flags + b('=') } }, new String('b=c'), 'plain']; console.log(odd.map(escape).join('|'));
try { escape(5) } catch (e) { console.log(e.constructor.name) } try { escape(null) } catch (e) { console.log(e.constructor.name) }
const first = s => s.replace(/b(.)/, (m, a, at, all) => `[${m}${a}${at}${all}]`), text = s => s.replace(/(b)(.)?/g, '<$2$1$&>'), stick = s => s.replace(/a/y, '-');
console.log(first('abcbd'), first('b'), text('abcb'), stick('aab'), stick('baa'), stick('aab'));
const same = s => s.replace(/q/g, () => { throw new Error('called') }); console.log(same('abc')); try { same('aq') } catch (e) { console.log(e.message) }
const nest = s => s.replace(/[a-c]/g, m => m === 'a' ? nest('bc') : m.toUpperCase()); console.log(nest('abcabc'));
const old = RegExp.prototype.exec; let seen = 0; RegExp.prototype.exec = function (s) { seen++; return old.call(this, s) }; console.log(escape('a=b'), seen > 0); RegExp.prototype.exec = old; console.log(escape('c:d'));
