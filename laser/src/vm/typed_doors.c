/* Doors and tables for ArrayBuffer, typed arrays and DataView (s/typed.lsr), and for text as bytes and back (s/codes.lsr). */
#include "vm.h"
#include "doors.h"

/* What the rest of the runtime calls */
u32 buf_of(u32 r) { return s_buf_of(CAGE, r); }
void more_views(u32 b) { s_more_views(CAGE, b); }
void lost_view(u32 r) { s_lost_view(CAGE, r, LOST); }
bool bin_look(void) { return s_bin_look(CAGE); }
bool q_bytes(u64 o, u64 *x) { return s_q_bytes(CAGE, o, x); }

/* In C because MOVED and LOST are variables of C, which compiled programs read, and because it has to collect: the views of a buffer aren't
   listed anywhere, but whoever goes over all that is alive meets them. */
u32 MOVED;
void detach(u32 b) {
  MOVED++;
  u32 v = BUF(b)->view;
  if (v == NONE) { if (X.nogc) going(b); else { LOST = b; collect(); LOST = 0; } if (X.unwind) return; }
  else if (v) VIEW(v)->len = VIEW(v)->data = 0;
  BUF(b)->len = BUF(b)->data = BUF(b)->owner = BUF(b)->view = 0;
}
__attribute__((visibility("hidden"))) void ask_detach(S_Cage *m, u32 b) { detach(b); }

/* What node.h uses. It has bytes that don't lie in the heap, and lists of bytes from malloc, which Laser S can't be handed. */
static u32 ta_v(u64 v) { u32 r = body(v); return r && WHAT(r) == K_TA ? r : 0; }
static u32 ta_make(u8 t, u64 len, u32 proto) { return s_ta_make(CAGE, t, len, proto); }
static bool bytes_of(u64 v, u8 **p, u64 *len) { i64 at = s_bytes_of(CAGE, v, len); *p = H + at; return at >= 0; }
static bool all_ascii(const u8 *p, u64 n) { return s_is_ascii(p, n); }
static void utf8(Sb *b, u32 s) { u32 r = s_encoded(CAGE, s); if (r) sb_put(b, (char *)H + TA(r)->data, LEN(r)); }
static u64 bytes_u8(Sb *b) { u32 r = ta_make(1, b->n, IP(I_TA0 + 1)); if (!X.unwind) memcpy(H + VIEW(r)->data, b->p, b->n); free(b->p); FAIL; return REF(r); }
static bool from_utf8(const u8 *p, u64 n, bool strictly, u32 *out) {
  if ((u64)(p - H) >> 32) { u32 s = str_new((const char *)p, (u32)n); if (X.unwind || all_ascii(p, n)) { *out = s; return true; } p = S8(s); }
  *out = s_from_utf8(CAGE, (u32)(p - H), (u32)n, strictly); return *out != 0;
}
static const char B64[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/* Doors. Whoever calls a built-in function holds what it is handed, so arguments can go on in registers. */
#define SELF(name, call) static JS(name) { return s_##call; }
#define WITH0(name) SELF(name, name(CAGE, self))
#define WITH1(name) SELF(name, name(CAGE, self, ARG(0)))
#define WITH2(name) SELF(name, name(CAGE, self, ARG(0), ARG(1)))
#define WITH3(name) SELF(name, name(CAGE, self, ARG(0), ARG(1), ARG(2)))
#define EACH_TA(X) X(0, Int8Array) X(1, Uint8Array) X(2, Uint8ClampedArray) X(3, Int16Array) X(4, Uint16Array) X(5, Int32Array) X(6, Uint32Array) X(7, Float32Array) X(8, Float64Array) X(9, BigInt64Array) X(10, BigUint64Array) X(11, Float16Array)
#define NEW_TA(i, name) SELF(c_##name, typed_new(CAGE, i, ARG(0), ARG(1), ARG(2)))
EACH_TA(NEW_TA)
SELF(c_typed, c_typed(CAGE)) SELF(c_buffer, c_buffer(CAGE, ARG(0), ARG(1))) SELF(c_view, c_view(CAGE, ARG(0), ARG(1), ARG(2)))
SELF(b_isview, b_isview(CAGE, ARG(0))) WITH0(b_length) WITH0(b_gone) WITH0(b_fixed) WITH2(b_slice) WITH1(b_transfer)
DOOR(t_of) WITH3(t_from) WITH0(t_buffer) WITH0(t_offset) WITH0(t_tag) SELF(t_length, t_length(CAGE, self, false)) SELF(t_bytes, t_length(CAGE, self, true))
SELF(t_keys, t_over(CAGE, self, 0)) SELF(t_values, t_over(CAGE, self, 1)) SELF(t_entries, t_over(CAGE, self, 2))
WITH1(t_at) WITH3(t_fill) WITH3(t_within) WITH2(t_set) WITH2(t_slice) WITH2(t_subarray) WITH2(t_with) WITH1(t_join) WITH0(t_reverse) WITH0(t_toreversed) WITH2(t_map) WITH2(t_filter)
#define HOW(name, call, how) SELF(name, call(CAGE, self, ARG(0), ARG(1), how))
HOW(t_every, t_walk, 0) HOW(t_some, t_walk, 1) HOW(t_each, t_walk, 2) HOW(t_find, t_walk, 3) HOW(t_findindex, t_walk, 4) HOW(t_findlast, t_walk, 5) HOW(t_findlastindex, t_walk, 6)
#define COUNTED(name, call, how) SELF(name, call(CAGE, self, ARG(0), ARG(1), n, how))
COUNTED(t_indexof, t_seek, 0) COUNTED(t_lastindexof, t_seek, 1) COUNTED(t_includes, t_seek, 2) COUNTED(t_reduce, t_fold, false) COUNTED(t_reduceright, t_fold, true)
SELF(t_sort, t_sort(CAGE, self, ARG(0), false)) SELF(t_tosorted, t_sort(CAGE, self, ARG(0), true))
static JS(t_locale) { s_t_check(CAGE, self); FAIL; return s_ar_locale(CAGE, self, true); }
static JS(t_species) { return self; }
WITH0(v_buffer) WITH0(v_bytes) WITH0(v_offset)
#define VIEW_FN(name, t) SELF(v_get##name, v_get(CAGE, self, ARG(0), ARG(1), t)) SELF(v_set##name, v_set(CAGE, self, ARG(0), ARG(1), ARG(2), t))
VIEW_FN(Int8, 0) VIEW_FN(Uint8, 1) VIEW_FN(Int16, 3) VIEW_FN(Uint16, 4) VIEW_FN(Int32, 5) VIEW_FN(Uint32, 6) VIEW_FN(Float32, 7) VIEW_FN(Float64, 8) VIEW_FN(BigInt64, 9) VIEW_FN(BigUint64, 10) VIEW_FN(Float16, HALF)
SELF(c_encoder, c_encoder(CAGE)) WITH1(e_encode) WITH2(e_into) SELF(e_encoding, e_name(CAGE, self))
SELF(c_decoder, c_decoder(CAGE, ARG(0), ARG(1))) WITH2(d_decode) SELF(d_encoding, d_kept(CAGE, self, 0)) SELF(d_fatal, d_kept(CAGE, self, 1)) SELF(d_bom, d_kept(CAGE, self, 2))
#define U8_TEXT(name, hex) SELF(u_from##name, u8_from(CAGE, ARG(0), ARG(1), hex)) SELF(u_set##name, u8_set(CAGE, self, ARG(0), ARG(1), hex)) SELF(u_to##name, u8_text(CAGE, self, ARG(0), hex))
U8_TEXT(base64, false) U8_TEXT(hex, true)
SELF(g_btoa, g_btoa(CAGE, ARG(0), n)) SELF(g_atob, g_atob(CAGE, ARG(0), n))

#if defined __APPLE__ && __has_include("node.h")
#include "node.h"
#else
/* What Ibex's Node modules need from the system, kqueue and Apple's digests, isn't there on Android and Linux yet. Programs that don't use them are complete. */
u64 IO_CALLBACK = UNDEFV;
bool io_busy(void) { return false; } bool io_give(void) { return false; } void io_wait(f64 ms) { (void)ms; }
bool http_busy(void) { return false; } bool http_give(void) { return false; } bool http_look(void) { return false; } void http_trace(void) {}
static void init_node(void) {}
#endif
/* What the web defines can be seen in its prototype, but for the constructor. */
static void show_all(u32 p) { for (u32 i = 0; i < LEN(p); i++) if ((ENT(p)[i].key & ~FL(15)) != REF(word("constructor"))) ENT(p)[i].key &= ~FL(F_HID); }
void init_typed(void) {
  init_node();
  static const struct Def cb = { "ArrayBuffer", c_buffer, 1, D_CTOR }, bs[] = { { "isView", b_isview, 1, D_FN, Q_ANY }, { "@@species", t_species, 0, D_GET } }, bp[] = { { "byteLength", b_length, 0, D_GET }, { "maxByteLength", b_length, 0, D_GET }, { "resizable", b_fixed, 0, D_GET }, { "detached", b_gone, 0, D_GET }, { "slice", b_slice, 2 }, { "transfer", b_transfer, 0 }, { "transferToFixedLength", b_transfer, 0 } };
  u32 b = ctor(&cb, IP(I_BUFFER)); W.i[I_CBUFFER] = b; DEFS(b, bs); W.i[I_FISVIEW] = (u32)get(REF(b), REF(word("isView"))); DEFS(IP(I_BUFFER), bp); constant(IP(I_BUFFER), "@@toStringTag", REF(word("ArrayBuffer")), F_RO | F_HID);
  static const struct Def ct = { "TypedArray", c_typed, 0, D_CTOR }, ts[] = { { "from", t_from, 1 }, { "of", t_of, 0 }, { "@@species", t_species, 0, D_GET } }, tp[] = {
    { "buffer", t_buffer, 0, D_GET }, { "byteLength", t_bytes, 0, D_GET, 0, NF_TABYTES }, { "byteOffset", t_offset, 0, D_GET }, { "length", t_length, 0, D_GET, 0, NF_TALEN }, { "@@toStringTag", t_tag, 0, D_GET }, { "at", t_at, 1 }, { "copyWithin", t_within, 2 }, { "entries", t_entries, 0 }, { "every", t_every, 1 }, { "fill", t_fill, 1 }, { "filter", t_filter, 1 },
    { "find", t_find, 1 }, { "findIndex", t_findindex, 1 }, { "findLast", t_findlast, 1 }, { "findLastIndex", t_findlastindex, 1 }, { "forEach", t_each, 1 }, { "includes", t_includes, 1 }, { "indexOf", t_indexof, 1 }, { "join", t_join, 1 }, { "keys", t_keys, 0 }, { "lastIndexOf", t_lastindexof, 1 }, { "map", t_map, 1 },
    { "reduce", t_reduce, 1 }, { "reduceRight", t_reduceright, 1 }, { "reverse", t_reverse, 0 }, { "set", t_set, 1 }, { "slice", t_slice, 2 }, { "some", t_some, 1 }, { "sort", t_sort, 1 }, { "subarray", t_subarray, 2 }, { "toLocaleString", t_locale, 0 }, { "toReversed", t_toreversed, 0 }, { "toSorted", t_tosorted, 1 }, { "values", t_values, 0 }, { "with", t_with, 2 } };
  u32 c = ctor(&ct, IP(I_TYPED)), tpr = IP(I_TYPED); W.i[I_CTYPED] = c; { i64 i = d_find(IP(I_GLOBAL), REF(word("TypedArray"))); if (i >= 0) d_drop(IP(I_GLOBAL), i); }
  DEFS(c, ts); DEFS(tpr, tp); constant(tpr, "toString", get(REF(IP(I_ARRAY)), TV(toString)), F_HID); u64 v = get(REF(tpr), TV(values)); W.i[I_FTYPEDVALUES] = (u32)v; constant(tpr, "@@iterator", v, F_HID);
#define DEF_TA(i, name) { #name, c_##name, 3, D_CTOR },
  static const struct Def cs[] = { EACH_TA(DEF_TA) };
  for (u32 i = 0; i < 12; i++) { u32 k = W.i[I_CTA0 + i] = ctor(&cs[i], IP(I_TA0 + i)); MAP(extras(rbody(k)))->proto = c | F_REALM; constant(k, "BYTES_PER_ELEMENT", bits(TASIZE[i]), F_RO | F_HID | F_FIX); constant(IP(I_TA0 + i), "BYTES_PER_ELEMENT", bits(TASIZE[i]), F_RO | F_HID | F_FIX); }
  static const struct Def us[] = { { "fromBase64", u_frombase64, 1 }, { "fromHex", u_fromhex, 1 } }, up[] = { { "setFromBase64", u_setbase64, 1 }, { "setFromHex", u_sethex, 1 }, { "toBase64", u_tobase64, 0 }, { "toHex", u_tohex, 0 } };
  DEFS(W.i[I_CTA0 + 1], us); DEFS(IP(I_TA0 + 1), up);
#define DEF_V(name) { "get" #name, v_get##name, 1 }, { "set" #name, v_set##name, 2 }
#define DEF_N(name, t) { "get" #name, v_get##name, 1, D_FN, Q_NO, NF_DV + 2 * t }, { "set" #name, v_set##name, 2, D_FN, Q_NO, NF_DV + 2 * t + 1 }
  static const struct Def cv = { "DataView", c_view, 1, D_CTOR }, vp[] = { { "buffer", v_buffer, 0, D_GET }, { "byteLength", v_bytes, 0, D_GET, 0, NF_DVBYTES }, { "byteOffset", v_offset, 0, D_GET }, DEF_N(Int8, 0), { "getUint8", v_getUint8, 1, D_FN, Q_NO, NF_DVGETU8 }, { "setUint8", v_setUint8, 2, D_FN, Q_NO, NF_DVSETU8 }, DEF_N(Int16, 3), DEF_N(Uint16, 4), DEF_N(Int32, 5), DEF_N(Uint32, 6), DEF_N(Float32, 7), DEF_N(Float64, 8), DEF_V(BigInt64), DEF_V(BigUint64), DEF_V(Float16) };
  ctor(&cv, IP(I_VIEW)); DEFS(IP(I_VIEW), vp);
  static const char *const kinds[] = { "Int8", "Uint8", NULL, "Int16", "Uint16", "Int32", "Uint32", "Float32", "Float64" };
  for (u32 i = 0; i < 18; i++) if (kinds[i / 2]) { char b[16]; snprintf(b, sizeof b, "%s%s", i & 1 ? "set" : "get", kinds[i / 2]); W.i[I_DV0 + i] = (u32)get(REF(IP(I_VIEW)), REF(word(b))); }
  { struct Prop p; u32 n = W.i[I_TBYTES] = word("byteLength"); if (own(IP(I_VIEW), REF(n), &p)) W.i[I_GVBYTES] = p.get; if (own(tpr, REF(n), &p)) W.i[I_GTBYTES] = p.get; } constant(IP(I_VIEW), "@@toStringTag", REF(word("DataView")), F_RO | F_HID);
  static const struct Def ce = { "TextEncoder", c_encoder, 0, D_CTOR }, ep[] = { { "encoding", e_encoding, 0, D_GET }, { "encode", e_encode, 0 }, { "encodeInto", e_into, 2 } }, cd = { "TextDecoder", c_decoder, 0, D_CTOR }, dp[] = { { "decode", d_decode, 0 }, { "encoding", d_encoding, 0, D_GET }, { "fatal", d_fatal, 0, D_GET }, { "ignoreBOM", d_bom, 0, D_GET } }, g[] = { { "btoa", g_btoa, 1 }, { "atob", g_atob, 1 } };
  u32 pe = obj_new(G_OBJ, IP(I_OBJECT), 4), pd = obj_new(G_OBJ, IP(I_OBJECT), 4); MAP(pe)->proto |= F_PROTO; MAP(pd)->proto |= F_PROTO; ctor(&ce, pe); DEFS(pe, ep); show_all(pe); ctor(&cd, pd); DEFS(pd, dp); show_all(pd); constant(pe, "@@toStringTag", REF(word("TextEncoder")), F_RO | F_HID); constant(pd, "@@toStringTag", REF(word("TextDecoder")), F_RO | F_HID); DEFS(IP(I_GLOBAL), g);
  struct Prop s; const u64 k = REF(IP(I_CTYPED)), sy = SYM(SY_SPECIES); u32 f[2] = {0};
  if (own((u32)k, sy, &s)) f[0] = s.get;
  if (own(b, sy, &s)) f[1] = s.get;
  s_typed_begin(CAGE, f[0], f[1]);
}
