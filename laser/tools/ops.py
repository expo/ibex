# Writes the numbers of the instructions, and how long each of them is, into s/ops.lsr, for the loop, if they are not in there yet.
import os, collections
L = [x.split() for x in open('src/vm/ops.txt') if x.strip()]
t = '// The numbers of the instructions. tools/ops.py makes this from src/vm/ops.txt, where they are explained.\nuse cage\n' + ''.join(f'const O_{x[0]} = {i}\n' for i, x in enumerate(L))
# A list is the last thing in an instruction: how many there are, and 1 to 8 numbers of 16 bits for each.
fixed, lists = collections.defaultdict(list), collections.defaultdict(list)
for x in L:
    n = sum(2 if k in 'wsj' else 1 for k in x[1:] if k in 'drpiwsj') * 2 + 2
    many = {'l': 1, 'M': 2, 'N': 3, 'O': 4, 'T': 5, 'E': 8}.get(x[-1]) if len(x) > 1 else None
    if many: lists[n, many].append(x[0])
    else: fixed[n].append(x[0])
t += '// How many bytes the instruction at `pc` has.\nfn ins_len(heap: Heap, pc: u32) -> u32:\n\tmatch heap.b[pc]:\n'
for n, l in sorted(fixed.items()): t += '\t\t' + ', '.join('O_' + x for x in l) + f': return {n}\n'
for (n, k), l in sorted(lists.items()):
    if 'LOOPL' in l: # Beside how many registers it lists it has a number of its own: s/fast.lsr.
        l = [x for x in l if x[:4] != 'LOOP']; t += f'\t\tO_LOOPL, O_LOOPX: return 8 +% u32(heap.b[pc +% 6]) *% 2\n'
    t += '\t\t' + ', '.join('O_' + x for x in l) + f': return {n + 2} +% u32(heap.b[pc +% {n}..+2] as u16) *% {k * 2}\n'
t += '\t\t_: return 0\n'
f = 's/ops.lsr'
if not os.path.exists(f) or open(f).read() != t: open(f, 'w').write(t)
