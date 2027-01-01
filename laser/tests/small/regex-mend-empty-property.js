// Scripts that have a name but no character are refused, also those that only the system's library knows.
for (const x of ["sc=Hrkt", "scx=Hrkt", "Script=Katakana_Or_Hiragana", "sc=Hans", "sc=Blis", "scx=Kore", "sc=Zzzz", "sc=Zyyy", "scx=Zinh", "sc=Qaai", "gc=Cn", "sc=Kana"]) for (const flags of ["u", "v"])
  try { console.log(new RegExp("^\\P{" + x + "}$|^\\p{" + x + "}$", flags).test("a")); } catch (e) { console.log(e.message); }
