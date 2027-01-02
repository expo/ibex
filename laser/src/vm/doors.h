/* For the C file of a part in Laser S: the functions that programs see. DOOR(json_parse) leads to
   `pub fn s_json_parse(edit m: Cage, self: u64, at, n: u32, made: u64) -> u64`. `at`, `n`: see `arg` in s/runtime.lsr. */
u32 args_in(u32 n, const u64 *a), args_kept(u32 n, const u64 *a); // args_kept: on the stack also if they lie in the heap already
#define DOOR(name) static JS(name) { u32 at_ = args_in(n, a); FAIL; return s_##name(CAGE, self, at_, n, (u64)m); }
