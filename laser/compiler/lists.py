#!/usr/bin/env python3
"""lists.py [DIR]: writes lists.lsr from ops.txt and words.txt in DIR (../src/vm), which the C side gets its numbers from, too.
With --check it writes nothing and fails if lists.lsr isn't what they give any more: that is for whoever builds the compiler."""
import os, sys
here = os.path.dirname(os.path.abspath(__file__)); check = '--check' in sys.argv; rest = [a for a in sys.argv[1:] if a != '--check']
of = lambda name: [l for l in open(os.path.join(rest[0] if rest else f'{here}/../src/vm', name)).read().split('\n') if l]
ops = [l.split(' ') for l in of('ops.txt')]; words = [{'xiterator': '@@iterator', 'xtag': '@@toStringTag'}.get(w, w) for w in of('words.txt')]
rows = lambda l, n: ',\n'.join('\t' + ', '.join(l[i:i + n]) for i in range(0, len(l), n))
text = f'''// What the interpreter can do, and the texts that it refers to. lists.py wrote this from ops.txt and words.txt. Change those, and run it again.
sum Ins:
{rows([o[0] for o in ops], 16)}
// The operands of each. d, r: a register that is set or read. p: the same, or 0xffff for none. i: a number. w: one with 32 bits. s: a text. j: a place in the code.
// How many follow, and then so many times l: a register, M: 2, N: 3, O: 4, T: 5, E: 8 numbers.
const OPERANDS: u8[{max(len(o) - 1 for o in ops)}][{len(ops)}] = [
{rows(['"' + ''.join(o[1:]) + '"' for o in ops], 20)}]
const WORDS = "{' '.join(words)}"
const OPS = "{' '.join(o[0] for o in ops)}" // the names of `Ins`, for the header that the C of the runtime gets
'''
if check: sys.exit(0 if open(f'{here}/lists.lsr').read() == text else 'lists.lsr is not what ops.txt and words.txt give: run lists.py')
open(f'{here}/lists.lsr', 'w').write(text)
