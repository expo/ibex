// Names of functions stand in comments of what is written: nothing in them may end the comment, whoever thinks that a line ends there.
const breaks = ["\r", "\n", "\r\n", "\v", "\f", "\x1c", "\x1d", "\x1e", "\x85", "\u2028", "\u2029", "\0", "\x7f", "\\", "\\\n"];
const o = {
  "a\r#error": (x) => x + 1, "b\n#error": (x) => x + 2, "c\r\n#error": (x) => x + 3, "d\v#error": (x) => x + 4, "e\f#error": (x) => x + 5,
  "f\x1c#error": (x) => x + 6, "g\x1d#error": (x) => x + 7, "h\x1e#error": (x) => x + 8, "i\x85#error": (x) => x + 9, "j\u2028#error": (x) => x + 10,
  "k\u2029#error": (x) => x + 11, "l\0#error": (x) => x + 12, "m\x7f#error": (x) => x + 13, "n\\": (x) => x + 14, "o\\\n#error": (x) => x + 15, "\ttab": (x) => x + 16, "\ud800": (x) => x + 17,
};
let t = 0; for (let i = 0; i < 300; i++) for (const k of Object.keys(o)) t = o[k](t);
console.log(t, Object.keys(o).length, breaks.length, Object.values(o).map((f) => f.name.length).join());
