// Unterminated v-flag set subtraction `[a--` passes NONE to span(), causing u32 overflow in others().
for (const pat of ["[a--", "[a--b--", "[a&&", "[a---"]) {
  try {
    new RegExp(pat, "v");
    console.log(pat, "ok");
  } catch (e) {
    console.log(pat, e.name);
  }
}
