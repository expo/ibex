/* What compiled functions that are written in Laser S call. s/with.lsr says what each is for. `m` is the Cage, which lies
   where the heap does, so nobody needs it here. */
#define TO_S __attribute__((visibility("hidden")))
#define TO_S_COLD TO_S __attribute__((cold, noinline))
_Static_assert(offsetof(struct Run, top) == 0 && offsetof(struct Run, fuel) == 8 && offsetof(struct Run, unwind) == 16 && offsetof(struct Run, gc) == 20 && offsetof(struct Run, nogc) == 24 && offsetof(struct Run, sp) == 48 && offsetof(struct Run, result) == 128 && offsetof(struct Run, low) == 168 && offsetof(struct Run, cracked) == 176, "with.lsr knows these places");
static void kept(u32 site, const u64 *l, u32 n) { X.site = site; for (u32 i = 0; i < n; i++) SAVE[i] = l[i]; }
TO_S_COLD void rt_aside(void *m, u32 at, const u64 *l, u32 n) { for (u32 i = 0; i < n; i++) SAVE[at + i] = l[i]; }
/* What comes behind that. If there is nothing at all, the list has a 0 in it. */
static void last(u32 site, const u64 *l, u32 n) { u32 all = P.sites[site].n; X.site = site; for (u32 i = 0; i < n && i < all; i++) SAVE[all - (n < all ? n : all) + i] = l[i]; }
TO_S_COLD u64 rt_left(void *m, u32 site, const u64 *l, u32 n) { LEFT last(site, l, n); u64 r = resume(); return X.unwind ? 0 : r; }
TO_S_COLD u64 rt_left_firm(void *m, u32 site, const u64 *l, u32 n) { LEFT last(site, l, n); u64 r = resume(); if (X.unwind) return 0; if (X.cracked) { X.result = r; X.unwind = 3; return 0; } return r; }
TO_S u64 rt_asked(void *m, u32 site, const u64 *l, u32 n) { QUICK(site) kept(site, l, n); return resume(); }
TO_S_COLD bool rt_no_fuel(void *m, u32 line) { i64 f = refill(X.fuel); X.fuel = f; if (f >= 0) return false; leave(line, over_why()); return true; }
TO_S_COLD void rt_collect(void *m) { collect(); }
TO_S bool rt_deep(void *m, u32 line) { if (LIKELY((char *)__builtin_frame_address(0) >= X.stack)) return false; too_deep(line); return true; }
TO_S bool rt_leave_now(void *m) {
#ifdef STRESS
  return leave_now();
#else
  return false;
#endif
}
TO_S_COLD void rt_no_prop(void *m, u32 line, u64 v, u64 key, u32 set) { no_prop(line, v, key, set); }
TO_S_COLD void rt_no_call(void *m, u32 line, u64 v) { no_call(line, v); }
TO_S_COLD void rt_thrown(void *m, u32 line, u64 x) { X.unwind = 1; X.line = line; X.what = NULL; X.exc = x; }
TO_S_COLD u32 rt_more(void *m, u32 size) { return raw(size); }
TO_S_COLD void rt_grow(void *m, u32 r, u32 need, u32 size) { grow(r, need, size); }
TO_S_COLD void rt_ranks(void *m, u32 r) { ranks_again(r); }
TO_S void rt_shut(void *m, u32 r) { SHUT(r) }
TO_S void rt_shut_v(void *m, u64 v) { SHUT(v) }
TO_S bool rt_same(const void *m, u32 a, u32 b) { return a == b || HDR(a) == HDR(b) && LEN(a) == LEN(b) && str_eq(a, b); }
TO_S bool rt_ref_eq(const void *m, u32 a, u32 b) { return ref_eq(a, b); }
TO_S bool rt_val_eq(const void *m, u64 a, u64 b) { return val_eq(a, b); }
TO_S bool rt_eq(const void *m, u64 a, u64 b) { return eq_vv(a, b); }
TO_S bool rt_any_eq(const void *m, u32 a, u32 b) { return any_eq(a, b); }
TO_S bool rt_obj_eq(const void *m, u32 a, u32 b) { return obj_eq(a, b); }
TO_S bool rt_loose(const void *m, u64 a, u64 b) { return loose_vv(a, b); }
TO_S i32 rt_str_cmp(const void *m, u32 a, u32 b) { return str_cmp(a, b); }
TO_S i32 rt_less(const void *m, u64 a, u64 b) { return less_v(a, b); }
TO_S bool rt_true(const void *m, u64 x) { return true_v(x); }
TO_S bool rt_truthy(const void *m, u64 x) { return truthy(x); }
TO_S f64 rt_num(const void *m, u64 x) { return num_v(x); }
TO_S bool rt_fits(void *m, u64 x, u32 fit) { return fits(x, fit); }
TO_S bool rt_fitted(const void *m, u32 kind, u32 fit) { return FITTED[fit / 64][kind] >> fit % 64 & 1; }
TO_S bool rt_is_object(const void *m, u64 x) { return is_object(x); }
TO_S bool rt_is_class(const void *m, u32 class) { return LIVE[class] || old_live(class); }
TO_S bool rt_stands(const void *m, u32 r, u64 x) { return stands_for(r, x); }
TO_S u64 rt_key(const void *m, u64 x) { return key_of(x); }
TO_S i64 rt_idx(f64 x) { return idx(x); }
TO_S u8 rt_clamp(f64 x) { return clamp8(x); }
TO_S u32 rt_clz(u32 x) { return x ? __builtin_clz(x) : 32; }
TO_S f64 rt_mod(f64 x, f64 y) { return mod_d(x, y); }
TO_S f64 rt_pow(f64 x, f64 y) { return js_pow(x, y); }
TO_S f64 rt_max(f64 x, f64 y) { return js_max(x, y); }
TO_S f64 rt_min(f64 x, f64 y) { return js_min(x, y); }
TO_S f64 rt_atan2(f64 y, f64 x) { return atan2(y, x); }
TO_S f64 rt_math(u32 which, f64 x) {
  switch (which) {
    case 0: return sin(x); case 1: return cos(x); case 2: return tan(x); case 3: return asin(x); case 4: return acos(x); case 5: return atan(x);
    case 6: return exp(x); case 7: return log(x); case 8: return log2(x); case 9: return log10(x); case 10: return cbrt(x); case 11: return log1p(x);
    case 12: return expm1(x); case 13: return sinh(x); case 14: return cosh(x); case 15: return tanh(x); default: return js_sign(x);
  }
}
TO_S_COLD u32 rt_past_holes(const void *m, u32 r, u32 i) { return past_holes(r, i); }
TO_S_COLD void rt_it_moved(void *m, u32 t) { it_moved(t); }
TO_S_COLD i64 rt_map_moved(void *m, u32 r, u32 was, i64 i) { return map_moved(r, was, i); }
TO_S_COLD u64 rt_opened(void *m, u64 x, i32 what, u32 in, i64 at) { return opened(x, what, in, at); }
TO_S bool rt_is_map(const void *m, u64 x) { return is_obj(x) && (WHAT((u32)x) == K_MAP || WHAT((u32)x) == K_SET); }
TO_S bool rt_gaps(const void *m, u32 r) { return gaps(r); }
TO_S bool rt_is_gone(const void *m, u32 r) { return WHAT(r) == K_TA && !TA(r)->data; }
TO_S u32 rt_point(void *m, u32 r, i64 i) { return point(r, i); }
TO_S u32 rt_num_str(void *m, f64 x) { return num_str(x); }
TO_S u32 rt_bool_str(void *m, bool x) { return bool_str(x); }
TO_S u32 rt_str(void *m, u64 x) { return str_v(x); }
TO_S u32 rt_cat(void *m, const u32 *l, u32 n) { return str_cat(n, l); }
TO_S u64 rt_add(void *m, u64 a, u64 b) { return add_v(a, b); }
TO_S u32 rt_adds(void *m, u32 r, u32 more) { return str_adds(r, more); }
TO_S u32 rt_grows(void *m, u32 r, const u32 *l, u32 n) { return str_grows(r, n, l); }
TO_S u32 rt_join(void *m, u32 r, u32 was, u32 more, u32 own) { return str_join(r, was, more, own); }
TO_S u64 rt_peeked(void *m, u64 x, u32 was) { return peeked(x, was); }
TO_S void rt_seen(void *m, u32 r) { seen_r(r); }
TO_S u32 rt_chr(void *m, u32 unit) { return chr(unit); }
TO_S u32 rt_arr(void *m, u32 kind, u32 len, u32 cap, u32 size) { return arr_new(kind, len, cap, size); }
TO_S u32 rt_list(void *m, u32 cap) { return list_new(cap); }
TO_S u32 rt_rest_of(void *m, const u64 *l, u32 n, u32 kind) { return (u32)rest_of(n, l, 0, kind); }
TO_S u64 rt_rest_own(void *m, u64 x, u32 size) { return rest_own(x, size); }
TO_S u32 rt_as_kind(void *m, u32 r, u32 kind) { return as_kind(r, kind); }
TO_S u64 rt_dict_at(const void *m, u32 r, u32 name, u32 cache) { return dict_at(r, name, &DICTAT[cache]); }
TO_S bool rt_dict_has(const void *m, u32 r, u32 name, u32 cache) { return dict_look(r, name, &DICTAT[cache]) >= 0; }
TO_S void rt_dict_to(void *m, u32 r, u32 name, u64 x, u32 cache) { dict_to(r, name, x, &DICTAT[cache]); }
TO_S u64 rt_dict_get(const void *m, u32 r, u32 name) { return dict_get(r, name); }
TO_S void rt_dict_set(void *m, u32 r, u32 name, u64 x) { dict_set(r, name, x); }
TO_S void rt_drop(void *m, u32 r, u32 name) { map_drop(r, map_find_str(r, name)); }
TO_S bool rt_inherited(const void *m, u32 name) { return inherited(name); }
TO_S bool rt_is_proto(const void *m, u32 name) { return is_proto(name); }
TO_S u64 rt_old_proto(void *m, u32 class) { return old_proto(class); }
TO_S u64 rt_its_proto(void *m, u32 class) { return its_proto(class); }
TO_S bool rt_is_live(const void *m, u32 class) { return LIVE[class]; }
TO_S bool rt_is_held(const void *m, u32 i) { return ISHELD[i]; }
TO_S void rt_gap_v(void *m, u32 r, i64 to) { gap_v(r, to); }
TO_S void rt_gap_h(void *m, u32 r, i64 to) { gap_h(r, to); }
/* What is tried before the interpreter is asked. `m` is nowhere needed, `t` gets what it gives. */
TO_S bool try_len(void *m, u64 o, u64 *t) { return l_len(o, t); }
TO_S bool try_own_get(void *m, u64 o, u32 name, u32 cache, u64 *t) { return q_own_get(o, name, cache, t); }
TO_S bool try_private(void *m, u64 o, u32 name, u32 brand, u64 *t) { return q_private(o, name, brand, t); }
TO_S bool try_read_native(void *m, u64 o, u32 name, u32 cache, u64 *t) { return (*t = n_read(o, name, cache)) != HOLE; }
/* byteLength of binary data, which is a getter: without this the interpreter would be asked each time. */
TO_S bool try_bytes(void *m, u64 o, u64 *t) { return q_bytes(o, t); }
TO_S bool try_read(void *m, u64 o, u32 name, u32 cache, u64 *t) { return (*t = g_read(o, name, cache)) != HOLE; }
TO_S bool try_read_nth(void *m, u64 o, i64 i, u64 *t) { return (*t = g_nth(o, i)) != HOLE; }
TO_S bool try_read_at(void *m, u64 o, u64 k, u64 *t) { return (*t = g_read_at(o, k)) != HOLE; }
TO_S bool try_got(void *m, u64 o, u32 name, u32 cache, u32 site, u64 *t) { return q_got(o, name, cache, site, t); }
TO_S bool try_trap_len(void *m, u64 o, u32 site, u64 *t) { return q_proxy_len(o, site, t); }
TO_S bool try_trap_get_at(void *m, u64 o, u64 k, u32 site, u64 *t) { return q_proxy_geti(o, k, site, t); }
TO_S bool try_own_set(void *m, u64 o, u32 name, u32 cache, u64 x, u64 *t) { return (*t = UNDEFV, q_own_set(o, name, cache, x)); }
TO_S bool try_set(void *m, u64 o, u32 name, u32 cache, u64 x, u64 *t) { return (*t = UNDEFV, q_set(o, name, cache, x)); }
TO_S bool try_set_at(void *m, u64 o, u64 k, u64 x, u64 *t) { return (*t = UNDEFV, q_seti(o, k, x)); }
TO_S bool try_sets(void *m, u64 o, u32 name, u64 x, u32 site, u64 *t) { return (*t = UNDEFV, q_sets(o, name, x, site)); }
TO_S bool try_trap_set_at(void *m, u64 o, u64 k, u64 x, u32 site, u64 *t) { return (*t = UNDEFV, q_proxy_seti(o, k, x, site)); }
TO_S bool try_has_private(void *m, u64 o, u32 name, u64 *t) { return q_hasp(o, name, t); }
TO_S bool try_delete_at(void *m, u64 o, u64 k, u64 *t) { return (*t = VBOOL(1), q_deli(o, k)); }
TO_S bool try_cell(void *m, u64 c, u64 *t) { return q_cget(c, t); }
TO_S bool try_set_cell(void *m, u64 c, u64 x, u64 *t) { return (*t = UNDEFV, q_cset(c, x)); }
TO_S bool try_global(void *m, u32 g, u64 *t) { return q_gget(g, t); }
TO_S bool try_set_global(void *m, u32 g, u64 x, u64 *t) { return (*t = UNDEFV, q_gset(g, x)); }
TO_S bool try_native(void *m, u32 name, u64 *t) { return q_global(name, t); }
TO_S bool try_fun(void *m, u32 g, const u64 *l, u32 n, u64 *t) { return (W.begun && (*t = q_fun(g, l), 1)); }
TO_S bool try_codes(void *m, u64 x, u64 *t) { return q_codes(x, t); }
TO_S bool try_empty_list(void *m, u64 *t) { return (W.begun && (*t = REF(list_new(0)), 1)); }
TO_S bool try_spread_list(void *m, u64 x, u32 made, u64 *t) { return q_arr_spread(x, made, t); }
TO_S bool try_list(void *m, u32 made, const u64 *l, u32 n, u64 *t) { return q_list(made, n, l, t); }
TO_S bool try_literal(void *m, u32 made, const u64 *l, u32 n, u64 *t) { return q_lit(made, n / 2, l, t); }
TO_S bool try_literal_at(void *m, u32 made, const u64 *l, u32 n, u64 *t) { return q_lit_at(made, n / 2, (u64 *)l, t); }
TO_S bool try_parts(void *m, u32 made, const u64 *l, u32 n, u64 *t) { return q_parts(made, n / 2, l, t); }
TO_S bool try_take(void *m, u64 x, u32 most, u64 *t) { return q_take(x, most, t); }
TO_S bool try_key(void *m, u64 x, u64 *t) { return (*t = x, is_text_v(x)); }
TO_S bool try_cat(void *m, const u64 *l, u32 n, u64 *t) { return q_cat(n, (u64 *)l, t); }
TO_S bool try_regex(void *m, u32 text, u32 flags, u32 made, u64 *t) { return q_regex(text, flags, made, t); }
TO_S bool try_big(void *m, u32 at, u64 *t) { return (*t = REF(at), 1); }
TO_S bool try_arg_at(void *m, u64 k, const u64 *l, u32 n, u64 rest, u64 *t) { return q_argat(k, n, l, rest, t); }
TO_S bool try_omit(void *m, u64 x, u32 made, const u64 *l, u32 n, u64 *t) { return q_omit(x, made, n, l, t); }
TO_S bool try_cut(void *m, u64 call, u64 f, u64 k, u64 count, bool has, const u64 *l, u32 n, u32 made, u64 *t) { return q_cut(call, f, k, count, has, n - 1, l, made, t); }
TO_S bool try_settled(void *m, u64 x, u64 f, u64 self, u64 *t) { return (*t = x, k_settled(f, self, x)); }
TO_S bool try_copy_in(void *m, u64 to, u64 x, const u64 *l, u32 n, u64 *t) { return (*t = VBOOL(copy_in(to, x, n, l)), 1); }
TO_S bool try_pairs(void *m, u64 x, u64 *t) { return q_pairs(x, t); }
TO_S bool try_names(void *m, u64 x, u32 made, u64 *t) { return q_forin(x, made, false, t); }
TO_S bool try_still(void *m, u64 x, u64 k, u64 *t) { return still_at(x, k, t); }
TO_S bool try_open(void *m, u64 x, u64 *t) { return q_open(x, t); }
TO_S bool try_over(void *m, u64 x, u64 *t) { return q_over(x, t); }
TO_S bool try_step(void *m, u64 x, u64 i, u32 site, f64 top, u64 *t) { return l_step(x, i, site, top, t); }
TO_S bool try_more(void *m, u64 x, u64 i, u64 *t) { return l_more(x, i, t); }
TO_S bool try_at(void *m, u64 x, u64 i, u32 made, u64 *t) { return l_at(x, i, made, t); }
TO_S bool try_next(void *m, u64 x, u64 i, f64 top, u32 fit, u64 *t) { return l_next(x, i, top, fit, t); }
TO_S bool try_close(void *m, u64 x, bool quiet, u32 site, u64 *t) { return q_close(x, quiet, site, t); }
TO_S bool try_await(void *m, u64 x, u32 site, u64 *t) { return q_await(x, site, t); }
TO_S bool try_call(void *m, u64 f, u64 self, const u64 *l, u32 n, u32 site, u32 made, u64 *t) { return q_call(f, self, n, l, site, made, t); }
TO_S bool try_spread(void *m, u64 f, u64 self, const u64 *l, u32 n, u64 rest, u32 site, u32 made, u64 *t) { return q_spread(f, self, n, l, rest, site, made, t); }
TO_S bool try_new(void *m, u64 f, const u64 *l, u32 n, u32 site, u32 made, u64 *t) { return q_new(f, n, l, site, made, t); }
TO_S bool try_tests(void *m, u64 self, u64 x, u64 *t) { return q_test(self, x, t); }
TO_S bool try_typeof(void *m, u64 x, u32 number, u32 boolean, u32 none, u32 object, u32 text_, u64 *t) { return (*t = REF(isnum(x) ? number : x >= TAGB ? boolean : (u32)x == 0 ? none : (u32)x == 1 ? object : HDR((u32)x) < 2 ? text_ : (u32)type_fast(x)), 1); }
TO_S bool try_not(void *m, u64 x, u64 *t) { return (*t = VBOOL(!truthy(x)), 1); }
TO_S bool try_neg(void *m, u64 x, u64 *t) { return q_un(Q_NEG, x, t); }
TO_S bool try_plus(void *m, u64 x, u64 *t) { return q_un(Q_PLUS, x, t); }
TO_S bool try_bitnot(void *m, u64 x, u64 *t) { return q_un(Q_BITNOT, x, t); }
TO_S bool try_numeric(void *m, u64 x, u64 *t) { return q_un(Q_NUMERIC, x, t); }
TO_S bool try_textof(void *m, u64 x, u64 *t) { return q_un(Q_TEXTOF, x, t); }
TO_S bool try_add(void *m, u64 a, u64 b, u32 own, u64 *t) { return q_add(a, b, own, t); }
TO_S bool try_join(void *m, u64 a, u32 len, u64 b, u32 own, u64 *t) { return q_join(a, len, b, own, t); }
TO_S bool try_same(void *m, u64 a, u64 b, u64 *t) { return (*t = VBOOL(strict(a, b)), 1); }
TO_S bool try_not_same(void *m, u64 a, u64 b, u64 *t) { return (*t = VBOOL(!strict(a, b)), 1); }
TO_S bool try_eq(void *m, u64 a, u64 b, u64 *t) { return q_eq(a, b, 0, t); }
TO_S bool try_ne(void *m, u64 a, u64 b, u64 *t) { return q_eq(a, b, 1, t); }
TO_S bool try_inst(void *m, u64 a, u64 b, u64 *t) { return q_inst(a, b, t); }
TO_S bool try_has(void *m, u64 a, u64 b, u64 *t) { return q_has(a, b, t); }
TO_S bool try_sub(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_SUB, a, b, t); }
TO_S bool try_mul(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_MUL, a, b, t); }
TO_S bool try_div(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_DIV, a, b, t); }
TO_S bool try_mod(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_MOD, a, b, t); }
TO_S bool try_pow(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_POW, a, b, t); }
TO_S bool try_and(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_AND, a, b, t); }
TO_S bool try_or(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_OR, a, b, t); }
TO_S bool try_xor(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_XOR, a, b, t); }
TO_S bool try_shl(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_SHL, a, b, t); }
TO_S bool try_shr(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_SHR, a, b, t); }
TO_S bool try_ushr(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_USHR, a, b, t); }
TO_S bool try_lt(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_LT, a, b, t); }
TO_S bool try_le(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_LE, a, b, t); }
TO_S bool try_gt(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_GT, a, b, t); }
TO_S bool try_ge(void *m, u64 a, u64 b, u64 *t) { return q_bin(Q_GE, a, b, t); }
TO_S bool try_context(void *m, u64 f, u64 *t) { return k_context(f, t); }
TO_S bool try_context_to(void *m, u64 f, u64 x, u64 *t) { return k_context_to(f, x, t); }
TO_S bool try_pop(void *m, u64 f, u64 self, u64 *t) { return k_pop(f, self, t); }
TO_S bool try_push(void *m, u64 f, u64 self, u64 x, u64 *t) { return k_push(f, self, x, t); }
TO_S bool try_array_at(void *m, u64 f, u64 self, u64 i, u64 *t) { return k_at(f, self, i, t); }
TO_S bool try_code_at(void *m, u64 f, u64 self, u64 i, u64 *t) { return k_codeat(f, self, i, t); }
TO_S bool try_char_at(void *m, u64 f, u64 self, u64 i, u64 *t) { return k_charat(f, self, i, t); }
TO_S bool try_map_get(void *m, u64 f, u64 self, u64 k, u64 *t) { return k_get(f, self, k, t); }
TO_S bool try_map_has(void *m, u64 f, u64 self, u64 k, u64 *t) { return k_has(f, self, k, t); }
TO_S bool try_map_set(void *m, u64 f, u64 self, u64 k, u64 x, u64 *t) { return k_set(f, self, k, x, t); }
TO_S bool try_set_add(void *m, u64 f, u64 self, u64 k, u64 *t) { return k_add(f, self, k, t); }
TO_S bool try_replace(void *m, u64 f, u64 self, u64 x, u64 k, u32 site, u64 *t) { return k_replace(f, self, x, k, site, t); }
TO_S bool try_freeze(void *m, u64 f, u64 x, u32 site, u64 *t) { return k_freeze(f, x, site, t); }
TO_S bool try_is_nan(void *m, u64 f, u64 x, u64 *t) { return k_isnan(f, x, t); }
TO_S bool try_is_frozen(void *m, u64 f, u64 x, u64 *t) { return k_isfrozen(f, x, t); }
TO_S bool try_is_view(void *m, u64 f, u64 x, u64 *t) { return k_isview(f, x, t); }
TO_S bool try_is_prototype(void *m, u64 f, u64 self, u64 x, u64 *t) { return k_isproto(f, self, x, t); }
TO_S bool try_prototype(void *m, u64 f, u64 x, u64 *t) { return k_protoof(f, x, t); }
TO_S bool try_keys(void *m, u64 f, u64 x, u32 made, u64 *t) { return k_keys(f, x, made, 0, t); }
TO_S bool try_exec(void *m, u64 f, u64 self, u64 x, u32 site, u64 *t) { return k_exec(f, self, x, site, t); }
TO_S bool try_exec_quiet(void *m, u64 f, u64 self, u64 x, u32 site, u64 *t) { return k_exec0(f, self, x, site, t); }
TO_S bool try_test(void *m, u64 f, u64 self, u64 x, u32 site, u64 *t) { return k_test(f, self, x, site, t); }
TO_S bool rt_as_it_is(void *m, u64 x) { return as_it_is(x); }
TO_S u64 rt_args_from(void *m, u64 f, u64 x) { return args_from(f, x); }
TO_S bool rt_global_is(const void *m, u32 g) { return !GLOOSE[g]; }
TO_S bool rt_global_set(const void *m, u32 g) { return GSET[g]; }
TO_S void rt_sets_global(void *m, u32 g) { GSET[g] = 1; }
TO_S i64 rt_find(const void *m, u32 r, u64 k) { return map_find(r, k); }
TO_S i64 rt_find_any(const void *m, u32 r, u64 k) { return map_find_v(r, k); }
TO_S i64 rt_find_name(const void *m, u32 r, u32 k) { return map_find_str(r, k); }
TO_S u32 rt_map(void *m, u32 kind, u32 cap) { return map_new(kind, cap); }
TO_S u32 rt_map_cap(const void *m, u32 n) { return map_cap(n); }
TO_S void rt_map_put(void *m, u32 r, i64 at, u64 k, u64 x) { map_put(r, at, k, x); }
TO_S bool rt_map_drop(void *m, u32 r, i64 at) { return map_drop(r, at); }
TO_S void rt_map_clear(void *m, u32 r) { map_clear(r); }
TO_S u32 rt_dict(void *m, u32 kind, u32 cap) { return dict_new(kind, cap); }
TO_S void rt_dict_from(void *m, u32 t, u32 r) { if (!dict_all(t, r)) for (i64 i = map_next(r, 0); i < LEN(r); i = map_next(r, i + 1)) { u64 k = ENT(r)[i].key; if (LIKELY(HDR((u32)k) < 2)) dict_set(t, (u32)k, ENT(r)[i].val); else map_put(t, map_find(t, k), k, ENT(r)[i].val); } }
TO_S u32 rt_keys(void *m, u64 x, u32 kind) { u64 l; const struct Tab *t; return keys_at(x, kind, 0, &l, &t) ? (u32)l : 0; }
static u8 PUT_ORDER[256];
static Sb JS; static u8 *JS_ORDER; static u32 JS_AT, JS_ROOM;
TO_S u32 rt_ordered(const void *m, u32 r) { return in_order(r, PUT_ORDER); }
TO_S i64 rt_nth(const void *m, i64 i) { return PUT_ORDER[i]; }
TO_S void rt_type_error(void *m, u32 line, u32 what) { type_error(line, what ? "TypeError: Reduce of empty array with no initial value" : "TypeError: Cannot convert undefined or null to object"); }
TO_S bool rt_no_print(const void *m) { return grouped() || !may(MAY_PRINT); }
TO_S bool rt_no_clock(const void *m) { return !may(MAY_CLOCK); }
TO_S bool rt_no_random(const void *m) { return !may(MAY_RANDOM); }
TO_S f64 rt_random(void *m) { return math_rand(); }
TO_S f64 rt_now(const void *m, bool real) { return real ? now_ms() : perf_now(); }
TO_S bool rt_has_format(const void *m, u64 x) { return is_text(x) && has_format((u32)x); }
TO_S u32 rt_minus_zero(void *m, u64 x, u32 r) { return x == 1ull << 63 ? str_new("-0", 2) : r; }
TO_S void rt_log(void *m, bool errors, const u32 *l, u32 l_n) { FILE *f = errors ? stderr : stdout; if (errors) fflush(stdout); for (u32 i = 0; i < l_n; i++) { if (i) fputc(' ', f); print_str(f, l[i]); } fputc('\n', f); }
TO_S u64 rt_json_parse(void *m, u32 line, u32 r, u32 list, u32 dict) { u64 x = json_parse(line, r, list, dict); if (X.unwind == 1) { X.unwind = 0; X.what = NULL; return HOLE; } return x; }
TO_S u32 rt_radix(void *m, f64 x, i64 radix) { return radix_str(x, radix); }
TO_S u32 rt_fixed(void *m, f64 x, i64 digits) { return fixed_str(x, digits); }
TO_S bool rt_is_same(const void *m, u64 a, u64 b) { return is_same(a, b); }
TO_S f64 rt_hypot(const void *m, const f64 *l, u32 l_n) { return js_hypot(l_n, l); }
TO_S u32 rt_sub(void *m, u32 r, i64 from, i64 to) { return str_sub(r, from, to); }
TO_S i64 rt_text_in(const void *m, u32 r, u32 what, i64 from) { return str_find(r, what, from); }
TO_S bool rt_text_at(const void *m, u32 r, u32 what, i64 at) { return str_at(r, what, at); }
TO_S u32 rt_cased(void *m, u32 r, bool up) { return str_case(r, up); }
TO_S u32 rt_trim(void *m, u32 r) { return str_trim(r); }
TO_S u32 rt_repeat(void *m, u32 r, i64 n) { return str_repeat(r, n); }
TO_S u32 rt_pad(void *m, u32 r, i64 n, u32 with, bool start) { return str_pad(r, n, with, start); }
TO_S u32 rt_cut_out(void *m, u32 kind, u32 r, i64 from, i64 to, u32 size) { return arr_copy(kind, r, from, to, size); }
TO_S void rt_open(void *m, u32 r, i64 i, i64 n, u32 size) { arr_open(r, i, n, size); }
TO_S void rt_cut(void *m, u32 r, i64 i, i64 n, u32 size) { arr_cut(r, i, n, size); }
static u32 *JOINS; static i64 JOINED, JOIN_ROOM;
TO_S void rt_joining(void *m, i64 n) { JOINED = 0; if (n > JOIN_ROOM) { JOIN_ROOM = n; JOINS = realloc(JOINS, n * 4); } }
TO_S void rt_joins(void *m, u32 r) { JOINS[JOINED++] = r; }
TO_S u32 rt_joined(void *m) { return str_cat(JOINED, JOINS); }
TO_S u32 rt_ta(void *m, u32 kind, i64 n, u32 size) { return ta_new(kind, n, size); }
TO_S u32 rt_ta_part(void *m, u32 r, i64 from, i64 to, u32 size) { return ta_sub(r, from, to, size); }
TO_S u32 rt_loosened(const void *m) { return X.loose; }
TO_S u64 rt_over_on(void *m, u32 what, u64 l, u64 f, u64 on, u64 sum, i64 i, i64 n, u64 x, u64 got) { return over_on(what, l, f, on, sum, i, n, x, got); }
TO_S u64 rt_from_on(void *m, u64 r, u64 f, u64 on, i64 i, u64 rest, u64 got) { return from_on(r, f, on, i, rest, got); }
TO_S u64 rt_each_in(void *m, u64 x, u64 f, u64 on, u64 it) { return each_in(x, f, on, it); }
TO_S u64 rt_blanks(void *m, i64 n) { return blanks(n); }
TO_S u64 rt_super_gave(void *m, u64 x, u64 got) { return is_object(got) && got != x ? (X.self = got) : x; }
TO_S u64 rt_left_in(void *m, u32 gs, u32 site, const u64 *l, u32 l_n) { LEFT last(site, l, l_n); return resume_in(gs); }
TO_S void rt_stops(void *m, u32 gs, u32 pc, u32 at, u32 why) { GS(gs)->pc = pc; GS(gs)->at = at; X.yield = why; }
TO_S void rt_waits(void *m, u32 gs, u32 pc, u32 at) { GS(gs)->pc = pc; GS(gs)->at = at; }
TO_S u32 rt_gen_new(void *m, u32 f) { return gen_new(f); }
TO_S u64 rt_async_call(void *m, u32 gs) { return async_call(gs); }
TO_S void rt_it_bad(void *m, u32 pc, u64 x) { X.pc = pc; it_bad(x); }
TO_S u64 rt_it_op(void *m, u32 what, u64 x, u64 y, u32 site) { return it_op(what, x, y, site); }
TO_S bool rt_plain(const void *m) { return pr_plain(); }
TO_S bool rt_plain_val(const void *m, u64 x) { return pr_plain_val(x); }
TO_S bool rt_trouble(const void *m, bool firm) { return (X.unwind | X.broken) != 0 || (firm && X.cracked); }
TO_S f64 rt_compare(void *m, u64 f, u64 a, u64 b) { return compare(f, a, b); }
TO_S f64 rt_compared(void *m) { X.unwind = 3; return compared(); }
TO_S_COLD void rt_long(void *m, i64 n) { long_step((u64)n); }
TO_S void rt_no_gc(void *m, i32 by) { X.nogc += by; }
TO_S void rt_sorted_back(void *m, u32 r, u32 q, i64 n, i64 all) { sorted_back(r, HDR(q), H + ARR(q)->data, n, all); }
TO_S u32 rt_ta_slice(void *m, u32 kind, u32 r, i64 from, i64 to, u32 size) { if (to < from) to = from; u32 t = ta_new(kind, to - from, size); memcpy(H + TA(t)->data, H + TA(r)->data + from * size, (to - from) * size); return t; }
TO_S void rt_ta_move(void *m, u32 r, i64 at, u32 from, i64 n, u32 size) { memmove(H + TA(r)->data + at * size, H + TA(from)->data, n * size); }
TO_S u64 rt_left_of(void *m, u64 x, i64 from) { return left_of(x, from); }
TO_S u64 rt_left_in_map(void *m, u32 map, u32 what, u32 data, i64 from) { return left_in(map, (int)what, data, from); }
TO_S u64 rt_left_back(void *m, u32 site, const u64 *l, u32 l_n) { LEFT last(site, l, l_n); X.back = 1; return 0; }
TO_S void rt_js_put(void *m, const u8 *t, u32 t_n) { sb_put(&JS, (const char *)t, t_n); }
TO_S void rt_js_num(void *m, f64 x) { sb_num(&JS, x); }
TO_S void rt_js_text(void *m, u32 r) { sb_utf8(&JS, r, true); }
TO_S void rt_js_next(void *m) { if (JS.n && JS.p[JS.n - 1] != '[') sb_put(&JS, ",", 1); }
TO_S void rt_js_key(void *m, const u8 *t, u32 t_n) { if (JS.n && JS.p[JS.n - 1] != '{') sb_put(&JS, ",", 1); sb_put(&JS, (const char *)t, t_n); }
TO_S void rt_js_name(void *m, u32 r) { if (JS.n && JS.p[JS.n - 1] != '{') sb_put(&JS, ",", 1); sb_utf8(&JS, r, true); sb_put(&JS, ":", 1); }
TO_S bool rt_js_in(void *m) { if (JS.deep >= DEEP_END - 1) { JS.deep = DEEP_END; return false; } JS.deep++; return true; }
TO_S void rt_js_out(void *m) { if (JS.deep < DEEP_END) JS.deep--; }
TO_S u32 rt_js_done(void *m) { Sb b = JS; JS = (Sb){0}; JS_AT = 0; if (b.deep) { sb_free(&b); return 0; } return sb_str(&b); }
TO_S u32 rt_js_ordered(void *m, u32 r, u32 many) { if (JS_AT + many + 256 > JS_ROOM) JS_ORDER = realloc(JS_ORDER, JS_ROOM = 2 * JS_ROOM + many + 256); u32 n = in_order(r, JS_ORDER + JS_AT); JS_AT += many; return n; }
TO_S u32 rt_js_nth(const void *m, u32 many, u32 i) { return JS_ORDER[JS_AT - many + i]; }
TO_S void rt_js_drop(void *m, u32 many) { JS_AT -= many; }
#define ENDED if (X.unwind != 3) return 0; X.unwind = 0;
TO_S_COLD u64 rt_ended(void *m, u32 site, const u64 *l, u32 n) { ENDED return rt_left(m, site, l, n); }
TO_S_COLD u64 rt_ended_firm(void *m, u32 site, const u64 *l, u32 n) { ENDED return rt_left_firm(m, site, l, n); }
TO_S_COLD u64 rt_ended_in(void *m, u32 gs, u32 site, const u64 *l, u32 n) { ENDED return rt_left_in(m, gs, site, l, n); }
TO_S_COLD u64 rt_ended_back(void *m, u32 site, const u64 *l, u32 n) { ENDED return rt_left_back(m, site, l, n); }
