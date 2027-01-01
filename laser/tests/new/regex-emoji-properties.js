// The seven properties of texts: which single characters and which texts each one has, with the flag v, and that there are none with u.
const names = ['Basic_Emoji', 'Emoji_Keycap_Sequence', 'RGI_Modifier_Sequence', 'RGI_Flag_Sequence', 'RGI_Emoji_Modifier_Sequence', 'RGI_Emoji_Flag_Sequence', 'RGI_Emoji_Tag_Sequence', 'RGI_Emoji_ZWJ_Sequence', 'RGI_Emoji', 'rgi_emoji', 'Basic_Emoji=Yes'];
const texts = ['#\ufe0f\u20e3', '\u{1f1e9}\u{1f1ea}', '\u{1f1e9}', '\u{1f44b}\u{1f3fd}', '\u{1f44b}', '\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}', '\u{1f468}\u200d\u{1f469}\u200d\u{1f467}', '\u2764\ufe0f\u200d\u{1f525}', '\u2764\ufe0f', '\u2764', '\u00a9\ufe0f', '\u00a9', 'a', '\u{1f1e9}\u{1f1e9}', '\u{1f9d1}\u{1f3fb}\u200d\u{1fa70}'];
for (const n of names) {
  for (const flag of ['u', 'v']) {
    let re; try { re = new RegExp(`^\\p{${n}}$`, flag); } catch (e) { console.log(n, flag, e.name); continue; }
    let single = 0, sum = 0; for (let c = 0; c < 0x20000; c++) if (re.test(String.fromCodePoint(c))) { single++; sum = (sum * 31 + c) | 0; }
    console.log(n, flag, single, sum, texts.map(t => re.test(t) ? 1 : 0).join(''));
  }
  for (const all of [`\\P{${n}}`, `[^\\p{${n}}]`, `[\\p{${n}}--\\p{ASCII}]`, `[\\p{${n}}&&\\p{Emoji}]`]) { try { const re = new RegExp(all, 'gv'); console.log(all, 'x\u{1f600}#1\u2764\ufe0f'.match(re)?.length); } catch (e) { console.log(all, e.name); } }
}
console.log('\u{1f600}x\u{1f1e9}\u{1f1ea}1\ufe0f\u20e3\u{1f44b}\u{1f3fd}'.match(/\p{RGI_Emoji}/gv).map(t => t.length).join(' '), '\u{1f600}\u{1f1e9}\u{1f1ea}'.replace(/[\p{RGI_Emoji}--\q{\u{1f600}}]/gv, '_'));
