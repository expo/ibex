// A text split at empty places by an expression with the flag u falls apart into characters, not into halves of them
const t = '😀a😀😀b', hex = l => l.map(x => [...x].map(c => c.codePointAt(0).toString(16)).join('+')).join(' ');
console.log(hex(t.split(/a*/u)), hex(t.split(/x*/u)), hex(t.split(/a*/)), t.split(/(?:)/u).length, t.split(/(?:)/).length);
console.log(hex('\ud83d'.split(/x*/u)), hex('\ud83dab\ude00'.split(/x*/u)), hex('ab\ud83d'.split(/x*/u)), 'aXbxc'.split(/x*/u).join('|'), 'é😀é'.split(/é*/u).length);
