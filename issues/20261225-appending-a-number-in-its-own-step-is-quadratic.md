# Appending a number to a string in its own step is quadratic

**Status:** Open
**Systems:** VM
**Author:** Claude
**Date:** 2026-12-25

`s += "b" + i` appends in place. When the long string meets the number
directly, `concat_primitive` in `coerce.rs` copies the whole string.

```js
let s = "a";
for (let i = 0; i < 40000; i++) s = s + "b" + i;
```

Milliseconds in a release `ibex3` on a busy x86-64 Linux machine. The growth
matters here, not the absolute times.

| Loop body | 10,000 | 20,000 | 40,000 | Node, 40,000 |
| --- | ---: | ---: | ---: | ---: |
| `s = s + "b" + i` | 62 | 378 | 2,440 | 6 |
| `` s = `${s}b${i}` `` | 59 | 339 | 2,116 | 2 |
| `s += "b"; s += i` | 56 | 303 | 1,971 | 4 |
| `s = "b" + i + s` | 16 | 98 | 588 | 2 |
| `s += "b" + i` | 0 | 2 | 4 | 6 |

The first three could convert the number to a short string and then use the
same append path as two strings. The fourth puts the long string last.
