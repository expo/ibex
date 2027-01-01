/* Maps, sets and dictionaries: entries in the order they were added, with holes where some were taken out. When there
   is room for more than 8, a table of places by hash follows the entries. In a dictionary the names that are whole
   numbers come first, in order.
   The entries are in the object itself at first and later in a store of their own. Whatever goes over a Map remembers
   which entries it is in. When they move, the link in front of the old ones leads to the new ones. */
struct Link { u32 next, cap; };
struct Map { struct Hdr h; u32 cap, data, live, proto; struct Link l; };
struct Ent { u64 key, val; };
struct It { u32 hdr, map, pos, data; };
#define STORE 0xFFFFFFFFu
#define MAP(r) ((struct Map *)(H + (r)))
#define ENT(r) ((struct Ent *)(H + MAP(r)->data))
#define IT(r) ((struct It *)(H + (r)))
#define HOLE 0xFFFC000000000000ull
/* An element that was never set reads as undefined. */
/* Makes an array longer with places that are not set. */
FN void gap_v(u32 a, i64 to) { if ((u64)to > ARR(a)->cap) grow(a, (u64)to + 1, 8); fill_v(ARR(a)->data, LEN(a), to, HOLE); LEN(a) = (u32)to; }
FN void gap_g(u32 a, i64 to) { if ((u64)to > ARR(a)->cap) grow(a, (u64)to + 1, 4); fill_g(ARR(a)->data, LEN(a), to, 2); LEN(a) = (u32)to; }
FN void gap_h(u32 a, i64 to) { if ((u64)to > ARR(a)->cap) grow(a, (u64)to + 1, 4); fill_h(ARR(a)->data, LEN(a), to, NO_INT); LEN(a) = (u32)to; }
ALWAYS u64 there(u64 x) { return UNLIKELY(x == HOLE) ? UNDEFV : x; }
ALWAYS u32 there_g(u32 x) { return UNLIKELY(x == 2) ? 0 : x; }
ALWAYS u64 there_h(i32 x) { return UNLIKELY(x == NO_INT) ? UNDEFV : bits((f64)x); }
FN bool holes(u32 a) { u32 d = ARR(a)->data, n = LEN(a), k = 0; for (u32 i = 0; i < n; i++) k += WORD(d, i) == HOLE; return k; }
FN bool holes_g(u32 a) { const u32 *d = (const u32 *)(H + ARR(a)->data); u32 n = LEN(a), k = 0; for (u32 i = 0; i < n; i++) k += d[i] == 2; return k; }
FN bool holes_h(u32 a) { const i32 *d = (const i32 *)(H + ARR(a)->data); u32 n = LEN(a), k = 0; for (u32 i = 0; i < n; i++) k += d[i] == NO_INT; return k; }
/* `next`: where the entries went, with the lowest bit set if they were all taken out. `cap`: how much room was here
   once they have gone, and before that whether something may be going over them. */
#define LINK(d) ((struct Link *)(H + (d) - 8))
/* What has to be kept while something is going over entries: their store or, marked with a 2, the Map they are in. */
#define STORE_OF(m, d) ((d) == (m) + 32 ? (m) | 2 : (d) - 16)
#define MAP_BYTES(cap) ((u64)(cap) * 16 + ((cap) > 8 ? (u64)(cap) * 8 : 0))
/* What is COLD or calls s_… here is in s/maps.lsr. */
ALWAYS u32 map_new(u32 hdr, u32 cap) { if (cap > 256) return s_map_new(CAGE, hdr, cap); u32 m = alloc(hdr, 32 + MAP_BYTES(cap)); MAP(m)->cap = cap; MAP(m)->data = m + 32; return m; }
static u32 link_of(u32 d) { u32 to = LINK(d + 32)->next; return to ? (to & ~1u) - 16 : 0; }
IN u32 map_cap(u64 n) { u32 c = 4; while (c < n) c *= 2; return c; }
ALWAYS bool is_text(u64 k) { return k >> 48 == 0xFFFA && (u32)k > 1 && HDR((u32)k) < 2; }
/* Most texts are short. Both words are read, as nobody can guess which of two lengths it is. */
IN u32 hash_str(u32 s) { u32 n = LEN(s) << HDR(s); if (n > 16 || IS_SLICE(s)) return s_text_hash(CAGE, s); u32 one = __crc32cd(0, peek(s, 1)), two = __crc32cd(one, peek(s, 2)); return n > 8 ? two : n ? one : 0; }
ALWAYS u32 hash_num(u64 k) { return __crc32cd(0, k); }
/* Whether a key is the same text as a string that is not empty. */
ALWAYS bool same_text(u64 k, u32 s) { return k >> 48 == 0xFFFA && WORD((u32)k, 0) == WORD(s, 0) && peek((u32)k, 1) == peek(s, 1) && ((LEN(s) << HDR(s)) <= 8 || str_eq((u32)k, s)); }
/* Where a key is, or -1. The first is for keys that are only equal to themselves. */
ALWAYS i64 map_find(u32 m, u64 k) {
  struct Ent *e = ENT(m); u32 cap = MAP(m)->cap;
  if (cap <= 8) { for (u32 i = 0, n = LEN(m); i < n; i++) if (e[i].key == k) return i; return -1; }
  u32 *t = (u32 *)(e + cap), mask = cap * 2 - 1;
  for (u32 h = hash_num(k) & mask; t[h]; h = (h + 1) & mask) if (e[t[h] - 1].key == k) return t[h] - 1;
  return -1;
}
IN i64 map_find_str(u32 m, u32 s) {
  struct Ent *e = ENT(m); u32 cap = MAP(m)->cap; u64 k = TAGR | s;
  if (cap <= 8) {
    u32 n = LEN(m), low = s < X.low ? X.low : 0; bool more = false;
    for (u32 i = 0; i < n; i++) { if (e[i].key == k) return i; more |= (u32)e[i].key >= low; }
    // Two texts that are both there from the start are different.
    if (UNLIKELY(more && LEN(s))) {
      u64 w0 = WORD(s, 0), w1 = WORD(s, 1); u32 bytes = LEN(s) << HDR(s);
      for (u32 i = 0; i < n; i++) {
        u64 x = e[i].key;
        if ((u32)x >= low && x >> 48 == 0xFFFA && WORD((u32)x, 0) == w0 && WORD((u32)x, 1) == w1) {
          if (bytes <= 8) return i;
          return s_find_text(CAGE, m, s, i);
        }
      }
    }
    return -1;
  }
  u32 *t = (u32 *)(e + cap), mask = cap * 2 - 1, low = s < X.low ? X.low : 0;
  u64 w0 = WORD(s, 0), w1 = WORD(s, 1); u32 bytes = LEN(s) << HDR(s);
  for (u32 h = hash_str(s) & mask; t[h]; h = (h + 1) & mask) {
    u64 x = e[t[h] - 1].key;
    if (LIKELY(x == k)) return t[h] - 1;
    if (UNLIKELY((u32)x >= low && LEN(s) && x >> 48 == 0xFFFA && WORD((u32)x, 0) == w0 && WORD((u32)x, 1) == w1)) {
      if (bytes <= 8) return t[h] - 1;
      return s_find_text(CAGE, m, s, h);
    }
  }
  return -1;
}
/* A number as a key: 0 and -0 are the same. */
/* For rows of a grid that are gone through at the same time, each an element behind the one before. `d`: how far what one
   row gets to is from where a later one does, in the same row. `by`: from row to row. Whether the later one of two rows
   could get to an element first, and whether a later row starts from one that an earlier one writes. */
ALWAYS bool rows_clash(i64 d, i64 by, i64 wide, i64 n) { bool b = false; for (i64 m = 1; m < n; m++) { i64 x = d - m * by; b |= x < -m && x > -wide; } return b; }
ALWAYS bool row_starts(i64 d, i64 by, i64 wide, i64 n) { bool b = false; for (i64 m = 1; m < n; m++) b |= (u64)(d + m * by) < (u64)wide; return b; }
FN bool all_nums(const u64 *p, i64 n) { u64 bad = 0; for (i64 i = 0; i < n; i++) bad |= p[i] >= TAGR; return !bad; }
ALWAYS u64 key_num(f64 x) { return bits(canon(x + 0.0)); }
ALWAYS u64 key_v(u64 k) { return k == 1ull << 63 ? 0 : k; }
/* Big integers are the same key if they are the same number. KEY_BIG is their header, G_BIG. */
#define KEY_BIG 29u
ALWAYS bool is_big_key(u64 k) { return k >> 48 == 0xFFFA && (u32)k > 1 && HDR((u32)k) == KEY_BIG; }
IN i64 map_find_v(u32 m, u64 k) { return is_text(k) ? map_find_str(m, (u32)k) : UNLIKELY(is_big_key(k)) ? s_find_big(CAGE, m, (u32)k) : map_find(m, key_v(k)); }
IN void map_link(u32 m, u32 i) {
  struct Ent *e = ENT(m); u32 cap = MAP(m)->cap, *t = (u32 *)(e + cap), mask = cap * 2 - 1; u64 k = e[i].key;
  u32 h = (is_text(k) ? hash_str((u32)k) : UNLIKELY(is_big_key(k)) ? s_big_hash(&CAGE->h, (u32)k) : hash_num(k)) & mask;
  while (t[h]) h = (h + 1) & mask;
  t[h] = i + 1;
}
/* How much room the last object of a kind needed that had to grow, and for how many more that is taken for granted. */
struct Grew { u8 cap, left; };
#ifdef VM
extern struct Grew DICT_ROOM[1024];
extern u16 WHERE[2048];
#else
struct Grew DICT_ROOM[1024];
u16 WHERE[2048];
#endif
IN u32 dict_new(u32 hdr, u32 cap) { struct Grew *g = &DICT_ROOM[hdr & 1023]; if (g->left && g->cap > cap) { g->left--; cap = g->cap; } return map_new(hdr, cap); }
/* Room for more. */
FN __attribute__((noinline)) void map_room(u32 m) {
  u32 old = MAP(m)->cap; s_map_room(CAGE, m); u32 cap = MAP(m)->cap;
  if (cap > old && cap <= 64) { struct Grew *g = &DICT_ROOM[HDR(m) & 1023]; g->cap = (u8)cap; g->left = g->left > 56 ? 64 : g->left + 8; }
}
/* Adds a key that is not there yet. */
IN void map_add(u32 m, u64 k, u64 v) {
  if (UNLIKELY(LEN(m) == MAP(m)->cap)) map_room(m);
  u32 i = LEN(m)++; struct Ent *e = ENT(m) + i; e->key = k; e->val = v; MAP(m)->live++;
  if (MAP(m)->cap > 8) map_link(m, i);
}
/* Sets what belongs to a text, with one hash for the look and for putting it in. True if it was not there. */
IN bool map_set_str(u32 m, u32 s, u64 v) {
  struct Ent *e = ENT(m); u32 cap = MAP(m)->cap; u64 k = TAGR | s;
  if (cap <= 8 || LEN(m) == cap) { i64 i = map_find_str(m, s); if (i >= 0) { e[i].val = v; return false; } map_add(m, k, v); return true; }
  u32 *t = (u32 *)(e + cap), mask = cap * 2 - 1, low = s < X.low ? X.low : 0, h = hash_str(s) & mask;
  for (; t[h]; h = (h + 1) & mask) { u32 i = t[h] - 1; u64 x = e[i].key; if (x == k || ((u32)x >= low && LEN(s) && same_text(x, s))) { e[i].val = v; return false; } }
  u32 i = LEN(m)++; e[i].key = k; e[i].val = v; MAP(m)->live++; t[h] = i + 1; return true;
}
IN void map_put(u32 m, i64 at, u64 k, u64 v) { if (at >= 0) ENT(m)[at].val = v; else map_add(m, k, v); }
IN bool map_drop(u32 m, i64 at) { if (at < 0) return false; ENT(m)[at].key = HOLE; ENT(m)[at].val = UNDEFV; MAP(m)->live--; return true; }
IN void map_clear(u32 m) { s_map_clear(CAGE, m); }
/* Going over a Map starts with this, which gives the entries it is in now. */
ALWAYS u32 map_over(u32 m) { u32 d = MAP(m)->data; LINK(d)->cap = 1; return d; }
/* The place in the entries of today for place i in entries that have moved: after those that were before it and are
   still there. */
COLD i64 map_moved(u32 m, u32 d, i64 i) { return s_map_moved(CAGE, m, d, i); }
SPARES COLD void it_moved(u32 t) { s_it_find(CAGE, t); }
/* The next entry that is no hole. The first hole of several in a row knows where they end: its value is that number then. Nobody else reads that, so for whoever goes over a table
   this changes nothing, and `pure` says so. A loop, although it never takes a second turn: so the compiler knows on either way out whether it was the end, and no step waits for that. */
SPARES COLD __attribute__((pure)) u32 past_holes(u32 m, u32 i) { return s_past_holes(CAGE, MAP(m)->data, LEN(m), i); }
ALWAYS i64 map_next(u32 m, i64 i) { struct Ent *e = ENT(m); i64 n = LEN(m); while (i < n && e[i].key == HOLE) i = past_holes(m, (u32)i); return i; }

/* The number that a name like "12" stands for, or -1. */
IN i64 name_index(u32 s) {
  u32 n = LEN(s); u8 *p = S8(s);
  if (HDR(s) || n - 1 > 9 || p[0] - '0' > 9u) return -1;
  if (p[0] == '0') return n == 1 ? 0 : -1;
  u64 x = 0;
  for (u32 i = 0; i < n; i++) { if (p[i] - '0' > 9u) return -1; x = x * 10 + p[i] - '0'; }
  return x < 4294967295u ? (i64)x : -1;
}
/* Dictionaries of compiled code have no use for `proto`. It holds a bit for each name that was ever put in, by where the
   name is, or all bits after one that was made while the program ran, as that can be the same text as another. So most
   names that are not there are known not to be without a look at the entries. */
ALWAYS u32 name_bit(u32 s) { return s < X.low ? 1u << (s >> 3 & 31) : ~0u; }
ALWAYS bool never_had(u32 d, u32 name) { return name < X.low && !(MAP(d)->proto & 1u << (name >> 3 & 31)); }
FN void dict_add(u32 d, u32 s, u64 v) { s_dict_add(CAGE, d, s, v); }
IN u64 dict_get(u32 d, u32 s) { i64 i = map_find_str(d, s); return i < 0 ? UNDEFV : ENT(d)[i].val; }
/* Setting this one is no property but another prototype. */
IN bool is_proto(u32 s) { return LEN(s) == 9 && !HDR(s) && !memcmp(S8(s), "__proto__", 9); }
IN void dict_set(u32 d, u32 s, u64 v) {
  if (UNLIKELY(!HDR(s) && S8(s)[0] - '0' <= 9u)) { i64 i = map_find_str(d, s); if (i >= 0) ENT(d)[i].val = v; else dict_add(d, s, v); return; }
  if (never_had(d, s)) map_add(d, TAGR | s, v); else if (!map_set_str(d, s, v)) return;
  MAP(d)->proto |= name_bit(s);
}
/* All that a dictionary has for one that has nothing yet. False if that is not how it can be done. */
FN bool dict_all(u32 t, u32 r) { return s_dict_all(CAGE, t, r); }
/* The same for a name in the program, which remembers where it was the last time. A key with the same text is
   replaced by the name itself, so that the next look finds it at once. */
FN __attribute__((noinline)) i64 dict_look(u32 d, u32 name, u32 *at) {
  if (never_had(d, name)) return -1;
  // Dictionaries that have had the same names mostly have them in the same order.
  u16 *w = &WHERE[(MAP(d)->proto * 0x9E3779B1u >> 16 ^ name >> 3) & 2047]; u32 k = *w;
  if (LIKELY(k < LEN(d) && ENT(d)[k].key == (TAGR | name))) return *at = k;
  i64 i = map_find_str(d, name); if (i >= 0) { ENT(d)[i].key = TAGR | name; *at = (u32)i; *w = (u16)i; } return i; }
ALWAYS u64 dict_at(u32 d, u32 name, u32 *at) { u32 i = *at; struct Ent *e = ENT(d); if (LIKELY(i < LEN(d) && e[i].key == (TAGR | name))) return e[i].val; if (never_had(d, name)) return UNDEFV; i64 j = dict_look(d, name, at); return j < 0 ? UNDEFV : ENT(d)[j].val; }
ALWAYS void dict_to(u32 d, u32 name, u64 v, u32 *at) { u32 i = *at; struct Ent *e = ENT(d); if (LIKELY(i < LEN(d) && e[i].key == (TAGR | name))) { e[i].val = v; return; } i64 j = dict_look(d, name, at); if (j >= 0) ENT(d)[j].val = v; else dict_add(d, name, v); }
/* The names that every object answers to, which a look by a computed name must not miss. */
FN __attribute__((noinline)) bool inherited_name(u32 s) {
  u32 n = LEN(s); if (HDR(s) || n < 7) return false;
  if (S8(s)[0] == '_' && S8(s)[1] == '_') return true;
  switch (n) {
    case 7: return !memcmp(S8(s), "valueOf", 7);
    case 8: return !memcmp(S8(s), "toString", 8);
    case 11: return !memcmp(S8(s), "constructor", 11);
    case 13: return !memcmp(S8(s), "isPrototypeOf", 13);
    case 14: return !memcmp(S8(s), "hasOwnProperty", 14) || !memcmp(S8(s), "toLocaleString", 14);
    case 20: return !memcmp(S8(s), "propertyIsEnumerable", 20);
  }
  return false;
}

/* Nearly all names are told apart by how long they are and how they begin. */
ALWAYS bool inherited(u32 s) {
  static const u8 first[32] = { [7] = 'v', [8] = 't', [11] = 'c', [13] = 'i', [14] = 'h', [20] = 'p' };
  u32 n = LEN(s); u8 c = S8(s)[0]; if (n < 7) return false;
  return UNLIKELY((n < 32 && c == first[n]) || c == '_' || (n == 14 && c == 't')) && inherited_name(s);
}

/* Generated programs supply both layout headers. lib_json.c adds CAGE for s_parse_text. */
u64 json_parse(int line, u32 s, u32 lhdr, u32 dhdr);
/* Whether a character is in a set of ranges, for those that are not in the first 128. */
FN bool in_ranges(u32 c, const u32 *r, int n) { int a = 0, b = n; while (a < b) { int m = (a + b) / 2; if (c > r[m * 2 + 1]) a = m + 1; else b = m; } return a < n && c >= r[a * 2]; }
