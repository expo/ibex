// rx_property copies name/value into C strings using strcmp, so NUL bytes inside \p{...} truncate the property name and are accepted.
for (const pat of ["\\p{L\x00}", "\\p{L\x00garbage}", "\\p{ASCII\x00x}", "\\p{sc\x00x=Latin}", "\\p{sc=Latin\x00x}"]) {
  let ok = true;
  try { new RegExp(pat, "u"); } catch (e) { ok = false; }
  console.log(JSON.stringify(pat), ok);
}
