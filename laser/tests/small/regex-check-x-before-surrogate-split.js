// In /u mode, the `before` filter (s.start == 8) calls next_two without skipping positions that land on the low surrogate of a pair.
for (const src of ["(?<!a)\\ude00", "\\B\\ude00", "(?<=😀)\\ude00", "(?<!a)[\\ude00b]"]) {
  const r = new RegExp(src, "u");
  console.log(src, r.exec("x\ud83d\ude00"));
}
