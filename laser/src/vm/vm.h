/* What the parts of the interpreter share: how it sees the program, the heap and JavaScript values. */
#ifndef MAIN
#define VM 1
#endif
#include "rt.h"
#include "maps.h"
#include "hand.h"
#include "words.h"

typedef const struct Made *Mk;
#ifdef COUNT
void made_plain(const char *why);
#endif
/* A built-in function. `self` and the arguments are kept from the collector by whoever calls. `m`: the kinds that the
   analysis expects of what is made at the place of the call. */
#define JS(name) u64 name(u64 self, u32 n, const u64 *a, Mk m)
typedef JS((*NatFn));
/* A property of a built-in object. A name that starts with @@ is a symbol. */
/* `quick`: when compiled code can call it without any preparation, as it then runs nothing of the program. */
/* Those that the interpreter does itself for ordinary arguments, without a call: `built_in` in s/calls.lsr. */
enum { NF_NONE, NF_PUSH, NF_POP, NF_ISARRAY, NF_CHARCODEAT, NF_MIN, NF_MAX, NF_POW, NF_ABS, NF_DVGETU8, NF_DVSETU8, NF_DVBYTES, NF_TALEN, NF_TABYTES, NF_ISSAFE, NF_CHARAT, NF_ROUND, NF_FLOOR, NF_CLZ32, NF_MGET, NF_MHAS, NF_SHAS, NF_MSET, NF_CALL, NF_APPLY, NF_HASOWN, /* s/fast.lsr and s/math.lsr count on this order */ NF_SQRT, NF_CEIL, NF_TRUNC, NF_FROUND, NF_IMUL, NF_SIN, NF_COS, NF_TAN, NF_EXP, NF_LOG, NF_ATAN, NF_TANH, NF_LOG2, NF_CBRT, NF_LAST = NF_CBRT,
  NF_DV /* then `get` and `set` of DataView for each kind of number by turns, in the order of typed arrays */ };
struct Def { char name[32]; NatFn fn; i8 len; u8 what, quick, fast; };
/* When a built-in function calls nothing of the program: always, if its arguments are texts and numbers, if it gets an
   index and an array, some that are known one by one, for an ordinary array, for a text with such arguments, and for Promise with anything
   that is no object. */
enum { Q_NO, Q_ANY, Q_TEXT, Q_INDEX, Q_APPLY, Q_CALL, Q_OWN, Q_EXEC, Q_PLAIN, Q_TEXTS, Q_PRESOLVE, Q_ARG, Q_SELF, Q_RAPPLY };
/* The quick ways to do something with values of any kind: each puts the result into the last argument if it could. */
bool q_exec(u64 self, u64 s, u64 *y);
bool q_own(u64 o, u64 k, u64 *x);
bool q_argat(u64 k, u32 n, const u64 *p, u64 rest, u64 *x);
SPARES bool q_bytes(u64 o, u64 *x);
bool q_codes(u64 a, u64 *x);
bool q_get(u64 o, u32 name, u32 at, u64 *x);
bool q_got(u64 o, u32 name, u32 at, u32 site, u64 *x);
__attribute__((noinline)) bool q_proxy_len(u64 o, u32 site, u64 *x);
__attribute__((noinline)) bool q_proxy_geti(u64 o, u64 k, u32 site, u64 *x);
__attribute__((noinline)) bool q_sets(u64 o, u32 name, u64 val, u32 site);
__attribute__((noinline)) bool q_proxy_seti(u64 o, u64 k, u64 val, u32 site);
bool q_arr_spread(u64 v, u32 made, u64 *x);
bool q_take(u64 v, u32 most, u64 *x);
bool q_parts(u32 made, u32 n, const u64 *p, u64 *x);
bool q_geti(u64 o, u64 k, u64 *x);
bool q_close(u64 t, bool quiet, u32 site, u64 *x);
bool q_keys(u64 v, u32 made, bool shared, u64 *y);
bool q_keys_at(u64 v, u32 h, bool shared, u64 *y);
/* Where the names in such a list are in the objects that have just these, in this order: `rank` says whether an object still
   has it. It stays as it is, and is only for lists that nobody writes to. */
struct Pos { u16 off, rank; u8 mem; };
struct Tab { u32 hdr, n; struct Pos at[]; };
extern const struct Tab *TAB, *NOTAB;
SPARES bool q_len(u64 o, u64 *x);
bool q_global(u32 name, u64 *x);
bool q_eq(u64 a, u64 b, bool not, u64 *x);
/* The operators that q_bin() and q_un() do, as src/hand.rs names them. */
enum { Q_SUB, Q_MUL, Q_DIV, Q_MOD, Q_POW, Q_AND, Q_OR, Q_XOR, Q_SHL, Q_SHR, Q_USHR, Q_LT, Q_LE, Q_GT, Q_GE, Q_NEG, Q_PLUS, Q_BITNOT, Q_NUMERIC, Q_TEXTOF };
SPARES bool q_bin(u32 op, u64 p, u64 q, u64 *x); SPARES bool q_un(u32 op, u64 p, u64 *x);
/* What a copy of a function that is made for certain objects has left to the interpreter. */
bool q_private(u64 o, u32 name, u32 brand, u64 *x); bool q_regex(u32 text, u32 flags, u32 made, u64 *x); bool q_list(u32 made, u32 n, const u64 *a, u64 *x);
/* How a copy that is made for certain objects fares, if the interpreter has to go on for it: how often and how long that was,
   and while both copies are timed, how much each has needed for how many calls. `bad` is 1 if the general copy does all
   calls from now on, and 2 while they are timed. */
struct Slip { u64 begun, took[2]; u32 n, calls[2], tries; u8 bad, now; bool in; };
u32 slip_turn(struct Slip *s); void slip_done(struct Slip *s);
SPARES u64 resume_for(struct Slip *s);
bool q_inst(u64 v, u64 c, u64 *x);
bool q_open(u64 v, u64 *x), q_over(u64 v, u64 *x);
bool q_forin(u64 v, u32 made, bool shared, u64 *x);
bool q_still(u64 v, u64 name, u64 *x);
u32 list_on(u64 t, u32 l, i64 i);
bool gaps(u32 r);
bool q_pairs(u64 v, u64 *x);
bool q_step(u64 t, u64 at, u32 site, u64 *x);
bool q_omit(u64 v, u32 made, u32 n, const u64 *not, u64 *x);
bool q_lit(u32 made, u32 n, const u64 *p, u64 *x); bool q_lit_at(u32 made, u32 n, u64 *p, u64 *x); bool q_gget(u32 g, u64 *x);
bool q_more(u64 t, u64 at, u64 *x);
bool q_at(u64 t, u64 at, u32 made, u64 *x);
bool q_next(u64 t, u64 at, u64 *x);
bool q_has(u64 k, u64 o, u64 *x);
bool q_add(u64 p, u64 q, bool own, u64 *x);
bool q_join(u64 p, u32 len, u64 q, u32 own, u64 *x);
bool q_cat(u32 n, u64 *a, u64 *x);
bool q_cget(u64 c, u64 *x);
bool q_call(u64 f, u64 self, u32 n, const u64 *a, u32 site, u32 made, u64 *x);
bool q_spread(u64 f, u64 self, u32 n, const u64 *a, u64 l, u32 site, u32 made, u64 *x);
IN bool free_name(u32 name);
bool q_new(u64 f, u32 n, const u64 *a, u32 site, u32 made, u64 *x);
/* A call of a function that is likely the one, by its header: `to` picks one of its compiled copies. False if none takes the arguments. */
#define aimed(to, h, f, self, n, a, site, x) (is_obj(f) && HDR((u32)(f)) == (h) && aimed_at(to, f, self, n, a, site, x))
bool q_hasp(u64 o, u32 name, u64 *x);
bool q_await(u64 v, u32 site, u64 *x);
bool q_test(u64 self, u64 s, u64 *x);
/* For each header whether that is an object with a list of names and values. Nothing is before there are any. */
extern u8 *DICTS;
/* Where the last property was that something asked for by a computed name. Whoever goes over the names of an object asks it,
   and others that are made in the same way, for one after the other. */
extern u32 HINT;
ALWAYS i64 near(const struct Ent *e, u32 n, u64 key) { u32 i = HINT; if (i < n && e[i].key == key) return i; if (++i < n && e[i].key == key) return HINT = i; return -1; }
#ifndef VM
/* Compiled code gets results through a variable of their own, so that its own ones can stay in registers. */
ALWAYS bool w_q_exec(u64 self, u64 s, u64 *y) { u64 y_ = 0; bool k_ = q_exec(self, s, &y_); *y = y_; return k_; }
ALWAYS bool w_q_own(u64 o, u64 k, u64 *x) { u64 y_ = 0; bool k_ = q_own(o, k, &y_); *x = y_; return k_; }
ALWAYS bool w_q_argat(u64 k, u32 n, const u64 *p, u64 rest, u64 *x) { u64 y_ = 0; bool k_ = q_argat(k, n, p, rest, &y_); *x = y_; return k_; }
ALWAYS bool w_q_bytes(u64 o, u64 *x) { u64 y_ = 0; bool k_ = q_bytes(o, &y_); *x = y_; return k_; }
ALWAYS bool w_q_get(u64 o, u32 name, u32 at, u64 *x) { u64 y_ = 0; bool k_ = q_get(o, name, at, &y_); *x = y_; return k_; }
ALWAYS bool w_q_geti(u64 o, u64 k, u64 *x) { u64 y_ = 0; bool k_ = q_geti(o, k, &y_); *x = y_; return k_; }
ALWAYS bool w_q_close(u64 t, bool quiet, u32 site, u64 *x) { u64 y_ = 0; bool k_ = q_close(t, quiet, site, &y_); *x = y_; return k_; }
ALWAYS bool w_q_keys(u64 v, u32 made, bool shared, u64 *y) { u64 y_ = 0; bool k_ = q_keys(v, made, shared, &y_); *y = y_; return k_; }
ALWAYS bool keys_at(u64 v, u32 h, bool shared, u64 *y, const struct Tab **tab) { u64 y_ = 0; bool k_ = q_keys_at(v, h, shared, &y_); *y = y_; *tab = k_ && shared ? TAB : NULL; return k_; }
ALWAYS bool w_q_len(u64 o, u64 *x) { u64 y_ = 0; bool k_ = q_len(o, &y_); *x = y_; return k_; }
ALWAYS bool w_q_global(u32 name, u64 *x) { u64 y_ = 0; bool k_ = q_global(name, &y_); *x = y_; return k_; }
ALWAYS bool w_q_eq(u64 a, u64 b, bool not, u64 *x) { u64 y_ = 0; bool k_ = q_eq(a, b, not, &y_); *x = y_; return k_; }
ALWAYS bool w_q_inst(u64 v, u64 c, u64 *x) { u64 y_ = 0; bool k_ = q_inst(v, c, &y_); *x = y_; return k_; }
ALWAYS bool w_q_open(u64 v, u64 *x) { u64 y_ = 0; bool k_ = q_open(v, &y_); *x = y_; return k_; }
ALWAYS bool w_q_over(u64 v, u64 *x) { u64 y_ = 0; bool k_ = q_over(v, &y_); *x = y_; return k_; }
ALWAYS bool w_q_forin(u64 v, u32 made, bool shared, u64 *x) { u64 y_ = 0; bool k_ = q_forin(v, made, shared, &y_); *x = y_; return k_; }
ALWAYS bool w_q_pairs(u64 v, u64 *x) { u64 y_ = 0; bool k_ = q_pairs(v, &y_); *x = y_; return k_; }
ALWAYS bool w_q_still(u64 v, u64 name, u64 *x) { u64 y_ = 0; bool k_ = q_still(v, name, &y_); *x = y_; return k_; }
ALWAYS bool w_q_step(u64 t, u64 at, u32 site, u64 *x) { u64 y_ = 0; bool k_ = q_step(t, at, site, &y_); *x = y_; return k_; }
ALWAYS bool w_q_lit(u32 made, u32 n, const u64 *p, u64 *x) { u64 y_ = 0; bool k_ = q_lit(made, n, p, &y_); *x = y_; return k_; }
ALWAYS bool w_q_gget(u32 g, u64 *x) { u64 y_ = 0; bool k_ = q_gget(g, &y_); *x = y_; return k_; }
ALWAYS bool w_q_omit(u64 v, u32 made, u32 n, const u64 *not, u64 *x) { u64 y_ = 0; bool k_ = q_omit(v, made, n, not, &y_); *x = y_; return k_; }
ALWAYS bool w_q_more(u64 t, u64 at, u64 *x) { u64 y_ = 0; bool k_ = q_more(t, at, &y_); *x = y_; return k_; }
ALWAYS bool w_q_at(u64 t, u64 at, u32 made, u64 *x) { u64 y_ = 0; bool k_ = q_at(t, at, made, &y_); *x = y_; return k_; }
ALWAYS bool w_q_next(u64 t, u64 at, u64 *x) { u64 y_ = 0; bool k_ = q_next(t, at, &y_); *x = y_; return k_; }
ALWAYS bool w_q_has(u64 k, u64 o, u64 *x) { u64 y_ = 0; bool k_ = q_has(k, o, &y_); *x = y_; return k_; }
ALWAYS bool w_q_add(u64 p, u64 q, bool own, u64 *x) { u64 y_ = 0; bool k_ = q_add(p, q, own, &y_); *x = y_; return k_; }
ALWAYS bool w_q_join(u64 p, u32 len, u64 q, u32 own, u64 *x) { u64 y_ = 0; bool k_ = q_join(p, len, q, own, &y_); *x = y_; return k_; }
ALWAYS bool w_q_cat(u32 n, u64 *a, u64 *x) { u64 y_ = 0; bool k_ = q_cat(n, a, &y_); *x = y_; return k_; }
ALWAYS bool w_q_cget(u64 c, u64 *x) { u64 y_ = 0; bool k_ = q_cget(c, &y_); *x = y_; return k_; }
ALWAYS bool w_q_new(u64 f, u32 n, const u64 *a, u32 site, u32 made, u64 *x) { u64 y_ = 0; bool k_ = q_new(f, n, a, site, made, &y_); *x = y_; return k_; }
ALWAYS bool w_q_spread(u64 f, u64 self, u32 n, const u64 *a, u64 l, u32 site, u32 made, u64 *x) { u64 y_ = 0; bool k_ = q_spread(f, self, n, a, l, site, made, &y_); *x = y_; return k_; }
ALWAYS bool w_q_call(u64 f, u64 self, u32 n, const u64 *a, u32 site, u32 made, u64 *x) { u64 y_ = 0; bool k_ = q_call(f, self, n, a, site, made, &y_); *x = y_; return k_; }
ALWAYS bool w_q_hasp(u64 o, u32 name, u64 *x) { u64 y_ = 0; bool k_ = q_hasp(o, name, &y_); *x = y_; return k_; }
ALWAYS bool w_q_await(u64 v, u32 site, u64 *x) { u64 y_ = 0; bool k_ = q_await(v, site, &y_); *x = y_; return k_; }
ALWAYS bool w_q_test(u64 self, u64 s, u64 *x) { u64 y_ = 0; bool k_ = q_test(self, s, &y_); *x = y_; return k_; }
#define q_exec w_q_exec
#define q_own w_q_own
#define q_argat w_q_argat
#define q_bytes w_q_bytes
#define q_get w_q_get
#define q_geti w_q_geti
#define q_close w_q_close
#define q_keys w_q_keys
#define q_len w_q_len
#define q_spread w_q_spread
#define q_new w_q_new
#define q_global w_q_global
#define q_eq w_q_eq
#define q_inst w_q_inst
#define q_open w_q_open
#define q_over w_q_over
#define q_forin w_q_forin
#define q_still w_q_still
#define q_pairs w_q_pairs
#define q_step w_q_step
#define q_omit w_q_omit
#define q_lit w_q_lit
#define q_gget w_q_gget
#define q_more w_q_more
#define q_at w_q_at
#define q_next w_q_next
#define q_has w_q_has
#define q_add w_q_add
#define q_join w_q_join
#define q_cat w_q_cat
#define q_cget w_q_cget
#define q_call w_q_call
#define q_test w_q_test
#define q_new w_q_new
#define q_await w_q_await
#define q_hasp w_q_hasp
#endif
bool rx_direct(u64 v, u32 sym, u32 n, u64 s, u64 x, u64 *out);
bool q_gset(u32 i, u64 v);
enum { D_FN, D_GET, D_SET, D_CTOR };

/* ---- objects */

/* Functions: which one, a dictionary with their properties once anything asks for them, the object that `super` starts
   from, the reference that everyone has if this was another form of it before, a copy in that form for compiled code,
   and the values they capture, which never change. */
struct Fun { u32 hdr, fn, props, home, was, as; u64 caps[]; };
#define FUN_BYTES(n) (sizeof(struct Fun) + 8ull * (n))
struct Nat { u32 hdr, props; const struct Def *def; u64 x; u32 fast, pad; };
struct Bound { u32 hdr, n, props, pad; u64 f, self, a[]; };
struct Pair { u32 hdr, pad, get, set; };
struct Re { u32 hdr, props, src, flags; u64 last; u32 prog, fixed; };
/* `props`: private names, which no trap ever sees. */
struct Proxy { u32 hdr, what, target, handler, props, pad; };
struct Ait { u32 hdr, what, of, pos; };
/* An iterator with its `next`, and what comes next for those that can say so without an object. */
struct ItRec { u32 hdr, pad, it, next; u64 val; };
struct PState { u32 hdr; u16 state, called; u32 list, handled; u64 value; };
/* `owner`: whose memory it is, if not its own. `view`: the only view of it, or NONE if there are several. */
struct Buf { u32 hdr, len, data, owner, props, view; };
/* A typed array as the interpreter makes it, and a DataView. The memory is its own or that of a buffer, and at 0 if the
   buffer has given it away. */
struct View { u32 hdr, len, data, buf, props, pad; };
struct Big { u32 hdr, len, neg, pad; u32 d[]; };
#define FUN(r) ((struct Fun *)(H + (r)))
#define NAT(r) ((struct Nat *)(H + (r)))
#define BND(r) ((struct Bound *)(H + (r)))
#define PAIR(r) ((struct Pair *)(H + (r)))
#define RE(r) ((struct Re *)(H + (r)))
#define PROXY(r) ((struct Proxy *)(H + (r)))
#define AIT(r) ((struct Ait *)(H + (r)))
#define ITREC(r) ((struct ItRec *)(H + (r)))
#define PS(r) ((struct PState *)(H + (r)))
#define BUF(r) ((struct Buf *)(H + (r)))
#define VIEW(r) ((struct View *)(H + (r)))
#define BIG(r) ((struct Big *)(H + (r)))
/* Dictionaries of the interpreter use the last fields of struct Map in their own way: `l.next` is something that
   belongs to the object, and `l.cap` how many entries there is room for in the object itself. */
#define SLOT(r) MAP(r)->l.next
#define INNER_CAP(r) (MAP(r)->l.cap & 0x0FFFFFFFu)
/* For arrays, in the dictionary that holds what does not belong to an ordinary one. */
#define X_LENRO (1u << 28)
#define X_SEALED (2u << 28)
#define X_FROZEN (4u << 28)
#define XBITS(r) MAP(r)->l.cap
/* The prototype of a dictionary is kept with these: nothing can be added, it is a prototype of something, and
   compiled code takes for granted that it stays as it is. */
#define F_NOEXT 1u
#define F_PROTO 2u
#define F_REALM 4u
#define PROTO(r) (MAP(r)->proto & ~7u)

/* The name of a property: a string of which there is only one, a symbol, or the index of an element. In an entry of a
   dictionary it comes with what is special about the property. */
#define KEYI(i) (0xFFFDull << 48 | (u64)(u32)(i))
#define IS_INDEX(k) ((k) >> 48 == 0xFFFD)
#define FL(f) ((u64)(f) << 32)
#define KEY_FLAGS FL(15)
#define FLAGS_OF(k) ((u32)((k) >> 32) & 15)
enum { F_RO = 1, F_HID = 2, F_FIX = 4, F_ACC = 8 };
/* One property: its value, or the functions of an accessor, 0 where there is none. */
struct Prop { u64 val; u32 get, set, flags; };
/* What is said about a property that is being defined: Desc in s/defining.lsr. */
enum { HAS_RO = 1, HAS_HID = 2, HAS_FIX = 4, HAS_VAL = 8, HAS_GET = 16, HAS_SET = 32 };

/* The objects that are always there. The first ones are prototypes. */
enum {
  I_OBJECT, I_FUNCTION, I_ARRAY, I_STRING, I_NUMBER, I_BOOLEAN, I_SYMBOL, I_BIGINT, I_ERROR, I_TYPEERROR, I_RANGEERROR, I_SYNTAXERROR, I_REFERENCEERROR, I_EVALERROR, I_URIERROR, I_AGGREGATEERROR,
  I_ITERATOR, I_ARRAYIT, I_MAPIT, I_SETIT, I_STRINGIT, I_REGEXPIT, I_WRAPIT, I_WRAPVALID, I_GENERATOR, I_ASYNCITERATOR, I_ASYNCGENERATOR, I_ASYNCFROMSYNC, I_GENFUNCTION, I_ASYNCFUNCTION, I_ASYNCGENFUNCTION, I_PROMISE, I_REGEXP, I_DATE,
  I_MAP, I_SET, I_WEAKMAP, I_WEAKSET, I_WEAKREF, I_FINALIZATION, I_BUFFER, I_VIEW, I_TYPED, I_TA0, I_TA11 = I_TA0 + 11,
  I_GLOBAL, I_COBJECT, I_CPROMISE, I_FPRESOLVE, I_CARRAY, I_CREGEXP, I_CTYPED, I_CBUFFER, I_CTA0, I_CTA11 = I_CTA0 + 11, I_FARRAYVALUES, I_FARRAYENTRIES, I_FARRAYNEXT, I_FTYPEDVALUES, I_FSELF, I_FMAPENTRIES, I_FMAPNEXT, I_FSETVALUES, I_FSETNEXT, I_FSTRINGIT, I_FSTRINGNEXT, I_FGENNEXT, I_FEXEC, I_FHASINSTANCE, I_FTHROWER, I_PTHROWER, I_REGISTRY,
  /* The methods of DataView by the kind of element, first the one that reads, and what gives the size of binary data. */
  I_DV0, I_DV17 = I_DV0 + 17, I_GVBYTES, I_GTBYTES, I_TBYTES, I_FHASOWN, I_FCALL, I_FISARRAY, I_FISSAFE, I_FPUSH, I_FAT, I_FREPLACE, I_FCHARAT, I_FISVIEW, I_FCONTEXT, I_FMGET, I_FMSET, I_FMHAS, I_FSHAS, I_FSADD, I_FWGET, I_FWHAS, I_FKEYS, I_FIS, I_FPROTOOF, I_FISFROZEN, I_FFREEZE, I_FSHOWN, I_FPOP, I_FISNAN, I_FTEST, I_ENV, I_CONSOLE, I_COUNT
};
enum { SY_ITERATOR, SY_ASYNCITERATOR, SY_HASINSTANCE, SY_TOPRIMITIVE, SY_TOSTRINGTAG, SY_SPECIES, SY_UNSCOPABLES, SY_SPREADABLE, SY_MATCH, SY_MATCHALL, SY_REPLACE, SY_SEARCH, SY_SPLIT, SY_DISPOSE, SY_ASYNCDISPOSE, SY_COUNT };

extern struct Prog P;
extern struct Kind *KT;
/* A program without compiled code, as the compiler writes it: where each part is and how much there is of it. */
enum { B_IMAGE, B_CODE, B_KS, B_LINES, B_FNS, B_CLASSES, B_METHODS, B_HANDLERS, B_TEMPLATES, B_STRINGS, B_GNAMES, B_LEXICAL, B_POLICY, B_ENUMS, B_COUNT };
struct Blob { u32 magic, caches; u32 at[B_COUNT][2]; };
#define BLOB_MAGIC 0x36786269u
/* Takes over a program. Gives false if this is none. */
bool load(const void *blob, u64 size);
/* What is to be done later: s/jobs.lsr knows it by the same names. `context`: a value that everything that happens later gets from where it was
   asked for (sy_context). `hook` and `timer`: functions of the Node modules, for when nothing is left to do and for timers without a function.
   `plain_in`: the epoch in which pr_check() said yes. */
struct Queue { u32 block, from, to, cap; };
struct Later {
  u64 context, hook, timer; struct Queue jobs, ticks, lonely, soon, clock; u32 timeouts, immediates, batch, epoch, then, species, plain_in; u8 usual, plain, part, over;
  struct { u32 hdr, epoch; } seen[32]; u64 ids; f64 now; u32 looked, given;
};
#define CONTEXT W.later.context
#define PR_EPOCH W.later.plain_in
/* What the interpreter keeps about the running program. */
struct World {
  /* The start is known in s/loop.lsr too. The globals. Where one is HOLE and the other is not, it is text that nothing else can see, which can grow. */
  u64 *gv; struct Cache *cache; u32 epoch;
  /* The header of the first form that the program can make while it runs, or NONE: s/calls.lsr, json.lsr and loop.lsr read it at WORLD + 20. What all places together remember. */
  u32 first; void *mega;
  /* Whether Array.prototype or Object.prototype have elements, which then show through every empty place. */
  u32 odd;
  /* The built-in function that is being called, for those that carry a value with them. `newt`: `new.target` for the call that is about to be made. `mode`: how the generator that is about to go on was resumed. */
  u32 fn, mode, refused; u64 newt; /* `refused`: the trap that was the last to say no, for the message, or 0. s/proxies.lsr */
  u32 i[I_COUNT], sy[SY_COUNT];
  u16 in_order[4]; /* 0, 1, 2, 3: for arguments that lie one after the other, where the interpreter has a list of registers */ u32 *protos, *stat; u64 *unused_three; bool unused_four;
  u32 unused_five; // the places of all others are known in s/world.lsr
  u32 bin; // The epoch in which `byteLength` was last seen to be the one that is built in.
  u8 *unused_too; // was a count for each function, which is now in `struct Root`
  u32 it_epoch; bool it_arrays, it_pairs, it_typed, it_maps, it_sets, it_strings, it_self;
  bool begun;
  bool above;
  /* The headers of the program's typed arrays, by what is in them. */
  u32 arrays[12], unused_six;
  /* What s/iter.lsr remembers: where `@@iterator`, `next` and `return` were, and the form of what `next` gives, or 0. */
  struct Cache it_near[3]; u32 it_form, it_slow, it_last, it_line; u64 it_gave;
  u32 it_props; // a WeakMap from iterators to the dictionaries with what they have of their own, or 0
  struct Later later;
};
#define W (*(struct World *)(HEAP_AT + W_AT))
_Static_assert(sizeof(struct World) <= W_ROOM && offsetof(struct World, epoch) == 16 && offsetof(struct World, i) == 56 && offsetof(struct World, mode) == 40 && GO_RETURN == 2 && I_GLOBAL == 55, "W_ROOM in rt.h and image.rs, World in s/loop.lsr");
void settle(void);
#define IP(x) W.i[x]
#define SYM(x) (TAGR | W.sy[x])
#ifdef REC
void rec_start(void); void rec_trace(void); void rec_class(u32 c, u64 parent, u32 f); // training.c
#endif
void write_patterns(const char *list, const char *to); // training.c

#define KIND(r) (&KT[HDR(r)])
#define WHAT(r) KT[HDR(r)].what
#define VBOOL(b) (TAGB | (u64)(bool)(b))
#define REF(r) (TAGR | (u64)(r))
#define NUMV(x) bits(canon((f64)(x)))
#define TV(name) (TAGR | T_##name)
#define FAIL if (UNLIKELY(X.unwind)) return UNDEFV
#define FAIL_VOID if (UNLIKELY(X.unwind)) return
#define FAIL0 if (UNLIKELY(X.unwind)) return 0
/* Puts a value where the collector finds it. The value first: working it out can use the same stack. */
/* The value goes there before the place moves on: clang then knows at the next one where that is. The other way round it has to ask the memory, since the
   value could have gone over it, and each of several in a row waits for the one before, and whoever reads them for all. */
#define KEEP(v) ({ u64 k_ = (v), *v_ = X.vsp; *v_ = k_; X.vsp = v_ + 1; k_; })
#define KEPT u64 *kept_ = X.vsp
#define DROP X.vsp = kept_
/* What `call` gives, with the values behind it held meanwhile. */
#define HOLDING(T, call, ...) ({ KEPT; u64 h_[] = { __VA_ARGS__ }; for (u32 i_ = 0; i_ < sizeof h_ / 8; i_++) KEEP(h_[i_]); T y_ = (call); DROP; y_; })
#define VS_END X.vs_end
#define ARG(i) ((i) < n ? a[i] : UNDEFV)
#define NONE 0xFFFFFFFFu

/* Where the object behind a value is, and 0 if it is no object. Symbols and big integers count as objects here. */
u32 forward(u32 r);
/* What a place for a constant leads to, which `forward` makes the first time. */
IN u32 led(u32 r) { u32 to = LEN(r); return LIKELY(to && WHAT(r) != K_ICE) ? to : forward(r); }
/* Whether it stands for another object that is there. In a frozen record the first property can be where that would be. */
#define STANDS(w) ((u32)(w) - K_LAZY <= K_FWD - K_LAZY)
IN u32 rbody(u32 r) { return UNLIKELY(WHAT(r) >= K_LAZY) ? led(r) : r; }
IN u32 body(u64 v) { if (v <= NULLV || v >= TAGB) return 0; u32 r = (u32)v, h = HDR(r); if (h < 2) return 0; return UNLIKELY(KT[h].what >= K_LAZY) ? led(r) : r; }
/* Where the compiler can see that the upper half says so, only the lower half is left to look at. */
ALWAYS bool is_ref(u64 v) { if (__builtin_constant_p(v >> 32) && v >> 32 == TAGR >> 32) return (u32)v > 1; return (u32)(v >> 32) == TAGR >> 32 && (u32)v > 1; }
IN bool is_text_v(u64 v) { return is_ref(v) && HDR((u32)v) < 2; }
IN bool nullish(u64 v) { return (v | 1) == NULLV; }
IN bool is_bool(u64 v) { return v >> 48 == 0xFFFB; }
IN u8 what_v(u64 v) { u32 r = body(v); return r ? WHAT(r) : K_TEXT; }
/* Whether a value is an object to JavaScript. */
IN bool is_object(u64 v) {
  if (v <= NULLV || v >= TAGB || HDR((u32)v) < 2) return false;
  u32 r = (u32)v; u8 w = WHAT(r); if (UNLIKELY(w >= K_LAZY && w != K_ICE)) { r = led(r); w = r ? WHAT(r) : K_SYM; }
  return w != K_SYM && w != K_BIG;
}
/* A record that is frozen and still in its place, the object behind a value for those who only read, and the kind that it had before. */
IN bool iced(u64 v) { return v > NULLV && v < TAGB && WHAT((u32)v) == K_ICE; }
/* `row` says how many times the number of kinds the header was moved: 2, and 3 for an array. Few know about those: as_is() gives everyone else an ordinary one. */
IN bool iced_arr(u32 r) { const struct Kind *k = KIND(r); return k->what == K_ICE && k->row == 3; }
IN u32 raw_of(u64 v) { return iced(v) ? (u32)v : body(v); }
IN u32 as_is(u64 v) { return iced(v) && !iced_arr((u32)v) ? (u32)v : body(v); }
IN const struct Kind *as_was(u32 r) { const struct Kind *k = KIND(r); return UNLIKELY(k->what == K_ICE) ? k - k->row * P.nkinds : k; }
IN bool is_big(u64 v) { return is_ref(v) && HDR((u32)v) == G_BIG; }
IN bool is_sym(u64 v) { return is_ref(v) && WHAT((u32)v) == K_SYM; }
IN bool is_hdr(u64 v, u32 h) { u32 r = body(v); return r && HDR(r) == h; }
ALWAYS bool formed(u32 r);
IN bool general_dict(u32 r) { return HDR(r) - G_OBJ <= G_EXTRA - G_OBJ; }
#define OWN_INST CAGE->kept.objects.has_instance        // whether the program has made any Symbol.hasInstance of its own
IN u64 proto_here(u64 f) { return s_proto_here(CAGE, f); }
IN u64 get_rare(u64 v, u64 sym) { return s_get_rare(CAGE, v, sym); }
bool size_usual(bool set);
IN u64 str_v8(const char *s) { return REF(str_new(s, (u32)strlen(s))); }

/* ---- what the program may do and how much it gets: s/limits.lsr, and policy.c for the signals and the environment */
void limits(void);
IN u64 denied(u32 what) { return s_denied(CAGE, what); } IN bool was_denied(u64 v) { return s_was_denied(CAGE, v); } IN bool stopped(void) { return s_stopped(CAGE); }
bool may_see(const char *name, u64 n);
IN bool spend(u64 k) { return !s_enough(CAGE, k); } /* True if the program has to stop. */
#define NEEDS(what) do { if (!may(what)) return denied(what); } while (0)
/* What is put on the heap in between is built in, and stays as it is if the policy says so. */
IN bool built_in(u32 r) { return r - X.from < X.walled; }

/* ---- properties: s/objects.lsr, and s/names_of.lsr for the names */
struct AtomCache { u32 s, a; };
#define ATC ((struct AtomCache *)(H + ATC_AT))
/* The one string with this text that is the name of properties. Those in the program are such strings already. */
IN u32 atom(u32 s) { if (s < P.low) return s; struct AtomCache *c = &ATC[s >> 3 & 1023]; return c->s == s ? c->a : s_name_far(CAGE, s); }
IN u64 key_text(u32 s) { if (!HDR(s) && LEN(s) && S8(s)[0] - '0' < 10u) { i64 i = name_index(s); if (i >= 0) return KEYI(i); } return REF(atom(s)); }
/* A name in the program. It can stand for an index. */
IN u64 key_name(u32 s) { if (HDR(s) < 2 && S8(s)[0] - '0' < 10u) return key_text(s); return REF(s); }
/* The key that the interpreter uses for one of a compiled dictionary, where a symbol is itself. */
IN u64 key_there(u64 k) { return UNLIKELY(HDR((u32)k) >= 2) ? k : key_text((u32)k); }
/* C enumeration can reject indexes and ordinary keys inline. S checks the private suffix and class table. */
IN bool is_private(u64 k) { return !IS_INDEX(k) && HDR((u32)k) < 2 && LEN((u32)k) && UNLIKELY(S8((u32)k)[0] - 1u < 2) && s_private_tail(CAGE, (u32)k); }
/* Forms only store string keys; only compiled layouts encode Symbol.iterator as T_xiterator. */
IN bool iterator_slot(const struct Kind *k, u32 s) { return UNLIKELY(s == T_xiterator) && k->form != S_FORMED; }
IN u64 key_of(u64 v) { return s_key_of(CAGE, v); }
IN u32 key_str(u64 key) { return s_key_text(CAGE, key); }
IN u64 key_val(u64 key) { return IS_INDEX(key) ? REF(key_str(key)) : REF((u32)key); }
/* What follows is in s/objects.lsr, s/defining.lsr and s/elements.lsr. An address in the heap says in its lower half where in there it is, and NULL is 0. */
#define PLACE_(p) ((u32)(u64)(p))
IN bool free_name(u32 name) { return s_free_name(CAGE, name); }
IN u32 obj_new(u32 hdr, u32 proto, u32 n) { return s_obj_new(CAGE, hdr, proto, n); }
IN u32 obj_of(u32 hdr, u32 proto, u32 n) { return s_obj_of(CAGE, hdr, proto, n); }
ALWAYS i64 d_find(u32 d, u64 key) { return prop_find(CAGE, d, key); }
IN void d_add(u32 d, u64 key, u64 val) { s_d_add(CAGE, d, key, val); }
IN void d_put(u32 d, u64 key, u64 val) { s_d_put(CAGE, d, key, val); }
IN void d_drop(u32 d, i64 i) { s_d_drop(CAGE, d, (u32)i); }
IN u32 proto_of(u32 r) { return s_proto_of(CAGE, r); }
IN bool other_proto(u32 r) { return s_other_proto(CAGE, r); }
IN u32 extras(u32 r) { return s_extras(CAGE, r); }
IN u32 fn_proto(u32 r) { return s_fn_proto(CAGE, r); }
IN void as_proto(u32 p) { s_as_proto(CAGE, p); }
/* An error has its `stack` from the start, but not among its properties: until somebody writes to it, it is worked out from the line behind SLOT.
   Then it moves to the others, and HOLE stands behind SLOT. */
IN bool stack_apart(u32 d) { return HDR(d) == G_ERROR && SLOT(d) && WORD(SLOT(d), 1) != HOLE; }
IN u32 *extras_at(u32 r) { u32 at = s_extras_at(CAGE, r); return at ? (u32 *)(H + at) : NULL; }
IN bool own(u32 r, u64 key, struct Prop *p) { return s_own(CAGE, r, key, (S_Own *)p); }
IN bool own_v(u64 v, u64 key, struct Prop *p) { return s_own_v(CAGE, v, key, (S_Own *)p); }
IN u64 get_key(u64 v, u64 key, u64 recv, struct Cache *c) { return s_get_key(CAGE, v, key, recv, PLACE_(c)); }
bool named(u64 o, u32 name, u64 *x);
IN u64 get(u64 v, u64 key) { return get_key(v, key, v, NULL); }
IN void put_c(u64 v, u64 key, u64 x, struct Cache *c) { s_put_c(CAGE, v, key, x, PLACE_(c)); }
IN void put(u64 v, u64 key, u64 x) { put_c(v, key, x, NULL); }
IN bool create(u64 v, u64 key, u64 x) { return s_create(CAGE, v, key, x); }
IN void create_or_throw(u64 v, u64 key, u64 x) { s_create_or_throw(CAGE, v, key, x); }
IN bool has_key(u64 v, u64 key) { return s_has_key(CAGE, v, key); }
enum { KEYS_STR = 1, KEYS_SYM = 2, KEYS_SHOWN = 4 };
IN bool extensible(u64 v) { return s_extensible(CAGE, v); }
IN bool prevent(u64 v) { return s_prevent(CAGE, v); }
IN bool make_fixed(u64 v, bool frozen) { return s_make_fixed(CAGE, v, frozen); }
bool is_fixed(u64 v, bool frozen);
IN void changed(u32 r) { s_changed(CAGE, r); }
u32 list_new(u64 cap);
IN u32 pair_new(u64 get, u64 set) { return s_pair_new(CAGE, get, set); }
IN u32 cell_new(u64 v) { return s_cell_new(CAGE, v); }
IN u32 a_len(u32 r) { const struct Kind *k = KIND(r); return k->what == K_ROW ? k->n : LEN(r); }
IN u32 a_cap(u32 r) { return s_a_cap(CAGE, r); }
u64 a_get(u32 r, i64 i);
IN u32 a_push(u32 r, u64 x) { return s_list_push(CAGE, r, x); }
IN u32 a_put(u32 r, i64 i, u64 x) { return s_list_put(CAGE, r, (u32)i, x); }
IN u32 a_long(u32 r, i64 n) { return s_list_to(CAGE, r, n); }
IN bool is_arr(u32 r) { u8 w = WHAT(r); return w == K_ARR || w == K_ROW; }
/* An array that has only its elements, all of them there if they are not HOLE, and can be changed at will. */
IN bool plain_arr(u32 r) { return KIND(r)->form == PLAIN || (KIND(r)->mine && is_arr(r)); }
IN u64 ta_at(u8 t, u32 p, i64 i) { return s_ta_at(CAGE, t, p, (u32)i); }
IN void ta_to(u8 t, u32 p, i64 i, u64 x) { s_ta_to(CAGE, t, p, (u32)i, x); }
extern const u8 TASIZE[], MSIZE[];
/* The typed arrays that hold big integers, and the one with numbers of two bytes. */
#define TAKES_BIG(t) ((u8)((t) - 9) < 2)
#define HALF 11
#define GONE(r) (!VIEW(r)->data)
/* While it is set, a collection takes the memory from every view of this buffer. */
extern u32 LOST; void going(u32 b), all_gone(void);

/* ---- layouts_doors.c, and s/layouts.lsr, s/orders.lsr, s/fits.lsr, s/forms.lsr, s/loosen.lsr, s/classes.lsr: objects in the form that compiled code knows */
/* A function that leaves nearly all registers as they are, for what is called often and does little. */
SPARES bool fits(u64 v, u32 at);
IN bool fits_first(u64 v, u32 at) { return s_fits_first(CAGE, v, at); }
/* Whether a value fits into an object of some kind where it is put now. */
#define fits_put(k, v, at) ({ u64 v_ = (v); u32 at_ = (at); fits(v_, at_) || ((k)->mine == 3 && UNLIKELY(!X.cracked) && fits_first(v_, at_)); })
IN void breaks(void) { s_breaks(CAGE); }
IN u32 loosen(u32 r) { return s_loosen(CAGE, r); }
/* The same for something that nothing else can see yet. */
IN u32 loosen_new(u32 r) { return s_loosen_new(CAGE, r); }
/* A training run writes down each value that did not fit: into a property ('p'), an element or a cell ('e'), a key ('k') or a global ('g'). */
#ifdef LOSSES
void miss(u32 h, char what, u32 name, u64 v);
#define MISS(h, what, name, v) miss(h, what, name, v);
/* What an operation of the program gave if that is why compiled code could not go on. It also ends for other reasons. */
#define TOOK(f, op, v, at) { u64 took_ = v; if (!fits(took_, at)) miss(f, 't', op, took_); }
void form_lost(u32 i, bool global);
#define FORM_LOST(i, global) form_lost(i, global);
#else
#define FORM_LOST(i, global)
#define MISS(h, what, name, v)
#define TOOK(f, op, v, at)
#endif
IN void leads_to(u32 r, u32 to) { s_leads_to(CAGE, r, to); }
IN u32 fun_copy(u32 r) { return s_fun_copy(CAGE, r); }
IN u64 as_made(u64 v, Mk m) { return P.nkinds ? s_as_made(CAGE, v, (u64)m) : v; }
void tables_in(void);
void fits_start(u32 n, u32 nkinds);
/* Whether something that isn't a number is known to fit. */
ALWAYS bool fits_known(u64 v, u32 at) {
  if (LIKELY(v < TAGB)) { u32 r = (u32)v; if (r < 2) return P.fits[at].bits >> r & 1; u32 h = HDR(r); return P.fitmap[at][h >> 3] >> (h & 7) & 1; }
  return is_bool(v) && P.fits[at].bits & ((u32)v ? 4u : 8u);
}
/* The same as fits(), sooner. */
ALWAYS bool fits_inline(u64 v, u32 at) { return !at || (!isnum(v) && LIKELY(fits_known(v, at))) || fits(v, at); }
#define FITS1(v, at) fits_inline(v, at)
ALWAYS bool fits_soon(u64 v, u32 at) { return fits_inline(v, at); }
u32 as_kind(u32 r, u32 h);
ALWAYS u64 rd_in(u32 p, u8 mem) {
  typedef u32 __attribute__((may_alias)) mu32; typedef i32 __attribute__((may_alias)) mi32;
  typedef i64 __attribute__((may_alias)) mi64; typedef f64 __attribute__((may_alias)) mf64;
  switch (mem) {
    case M_V: return *(any64 *)(H + p);
    case M_R: return REF(*(mu32 *)(H + p));
    case M_I32: return bits((f64)*(mi32 *)(H + p));
    case M_U32: return bits((f64)*(mu32 *)(H + p));
    case M_I64: return bits((f64)*(mi64 *)(H + p));
    case M_D: return bits(canon(*(mf64 *)(H + p)));
    case M_N: { u64 x = *(any64 *)(H + p); return x == UNDEFV ? x : bits(canon(dbl(x))); }
    case M_B: return VBOOL(*(H + p));
    case M_H: { i32 x = *(mi32 *)(H + p); return x == NO_INT ? HOLE : bits((f64)x); }
    case M_G: { u32 x = *(mu32 *)(H + p); return x == 2 ? HOLE : REF(x); }
    case M_O: { i32 x = *(mi32 *)(H + p); return x == NO_INT ? NULLV : bits((f64)x); }
    case M_U: { i32 x = *(mi32 *)(H + p); return x == NO_INT ? UNDEFV : bits((f64)x); }
  }
  return UNDEFV;
}
FN u64 rd(u32 p, u8 mem) { return rd_in(p, mem); }
IN void wr(u32 p, u8 mem, u64 v) { s_lay_down(CAGE, p, mem, v); }
/* Which slot a kind has for a key, or -1. */
IN i32 slot_of(const struct Kind *k, u64 key) { return (i32)s_place_of(CAGE, (u32)(k - KT), key); }
/* Forms that the interpreter makes for its objects (s/forms.lsr). They come after the program's own kinds, and only where there are none of those yet. */
#define FORMED 4
#define HEADS (KIND0 + P.nkinds * 4ull + 1 + S_FORMS)
extern struct FormsHead { u32 first, n, top, full; } *FT; // Forms in s/forms.lsr
ALWAYS bool formed(u32 r) { return KIND(r)->form == FORMED; }
#define PLACE(p) ((u32)((const u8 *)(p) - H)) // of something that lies in the heap
IN u32 form_for(u64 proto, u32 cap) { return s_form_for(CAGE, proto, cap); }
IN u32 form_literal(const u16 *p, u32 n, u32 cap) { return s_form_literal(CAGE, PLACE(p), n, cap); }
IN bool form_def(u32 r, u32 name, u64 x) { return s_form_def(CAGE, r, name, x); }
IN bool form_set(u32 r, u32 name, u64 x, struct Cache *c) { return s_form_set(CAGE, r, name, x, PLACE(c)); }
/* For a function that is called with `new`, by the prototype: the form that its objects begin with. */
struct Root { u32 proto, form, others, hint; };     // they lie behind the functions, from the end of that room down: root_of in s/calls.lsr
#define ROOT_OF(fn) ((struct Root *)(H + GLOBALS_AT) - 1 - (fn))
/* At a place that knows an object by its header, in the lowest bits of `at`: 0 the number of a slot, 1 what the prototypes gave,
   as long as nothing changes them. For forms 2 how far into the object, and 3 the prototypes again; in `SET` 3 is a new property, and `proto` the form with it. */
_Static_assert(offsetof(struct Buf, props) == offsetof(struct View, props), "bare_off");
/* Where objects of a kind say if they have something of their own: extras_at(). 0 if they don't, and for the others. */
IN u32 bare_off(u32 h) {
  if (h - G_MAP <= G_WSET - G_MAP) return offsetof(struct Map, proto);
  if (h == G_RE) return offsetof(struct Re, props);
  if (h - G_BUF <= G_TA11 - G_BUF) return offsetof(struct View, props);
  return 0;
}
IN void form_note(struct Cache *c, u32 h) { if (c->hdr != h) return; if (!(c->at & 3)) c->at = P.slots[c->at >> 2].off << 2 | 2; else if (c->at == 1) c->at = (bare_off(h) << 2) | 3; }
/* A getter or setter that an object of the program put on itself: the pair is where the value would be, with the flags in
   `pad`. Only kinds whose `key` is set have places for that, which have 4 in `absent`. Compiled code always asks for those. */
IN bool is_pair(const struct Slot *s, u64 x) { return UNLIKELY(s->absent & 4) && is_ref(x) && (u32)x > 1 && HDR((u32)x) == G_PAIR; }
/* Whether a place that has no pair now can have this value. */
/* The same as fits() for most numbers, and no if it is not that easy. Only for programs with compiled code: others have no table. */
ALWAYS bool fits_num(u64 v, u32 at) {
  const struct Fit *f = &P.fits[at]; f64 x = dbl(v);
  return isnum(v) && f->bits & 32 && x >= f->lo && x <= f->hi && v != 1ull << 63 && (!(f->num & 1) || x == __builtin_trunc(x));
}
IN bool takes_new(const struct Slot *s, u64 x) { return (!s->fit || fits_num(x, s->fit) || FITS1(x, s->fit)) && !((s->absent & 3) == 1 && x == UNDEFV); }
IN bool takes_put(const struct Kind *k, const struct Slot *s, u64 x) { return !((s->absent & 3) == 1 && x == UNDEFV) && fits_put(k, x, s->fit); }
IN bool takes(const struct Slot *s, u64 x) { return takes_new(s, x) && !(s->absent & 4); }
IN u64 slot_get(u32 r, const struct Slot *s) { return s->mem ? rd(r + s->off, s->mem) : s->known; }
/* The same as takes(), if an object has the property already. */
/* Whether an object has the property with a value, which is x if it does. */
IN bool has_slot(u32 r, const struct Slot *s, u64 x) { return !is_pair(s, x) && (s->rank ? RANK(r, s->rank) : !(s->absent && x == UNDEFV)); }
IN bool its_own(u32 r, const struct Slot *s) { return LIKELY(!W.above) || has_slot(r, s, slot_get(r, s)); }
/* What a place writes down as the header if the object's own place there can have a getter: no object has such a header, so all others look for themselves. */
#define PAIRED(h) ((h) | 1u << 31)
IN void slot_put(u32 r, const struct Slot *s, u64 x) { wr(r + s->off, s->mem, x); if (s->rank) rank_put(r, s->rank); }
/* Whether nothing above an object has a say in setting this property of it: it is there already, or no prototype got an
   accessor or something fixed after it was made. */
IN u32 class_proto(u32 cid) { return s_class_proto(CAGE, cid); }
/* A function that the program uses as a class. */
#define IS_OLD(c) (!(P.fns[P.classes[c].ctor].sort & S_CLASS))
u64 old_proto(u32 c), its_proto(u32 c);
bool old_live(u32 c);
/* Classes that have lost their form before the program made them. */
extern bool *EARLY;
bool copy_in(u64 to, u64 v, u32 n, const u64 *not);
u32 class_new(u32 cid, u64 parent, const u64 *R, const u16 *l);
IN void name_fn(u64 f, u64 key, const char *before) { s_name_fn(CAGE, f, key, (const u8 *)before, (u32)__builtin_strlen(before)); }
bool compiled_far(u32 fn, u32 env, u64 self, u32 n, const u64 *a, u64 *out);
#ifdef COUNT
void alone_at(u32 fn);
#define ALONE(fn) alone_at(fn)
#else
#define ALONE(fn)
#endif
/* Calls the first compiled copy of a function that takes these arguments. False if there is none. */
IN bool compiled(u32 fn, u32 env, u64 self, u32 n, const u64 *a, u64 *out) {
  const struct Fn *f = &P.fns[fn];
  if (HDR(env) != f->hdr && (f->env || f->ncaps && HDR(env) == G_FUNC)) { if (!f->env) { if (!s_as_captured(CAGE, fn, env)) return false; } else { if (HDR(env) != G_FUNC || !FUN(env)->as) return false; env = FUN(env)->as; } }
  if (LIKELY(P.aims != NULL) && P.aims[fn]) { if (LIKELY(P.aims[fn](env, self, n, a, out))) return true; if (f->nclones <= 6) { ALONE(fn); return false; } } // it has looked at all of them
  return compiled_far(fn, env, self, n, a, out);
}
bool ready(u32 n);
u64 global_get(u32 i);
u64 global_seen(u32 i); void global_set(u32 i, u64 v);

/* ---- values, calls and the loop: s/runtime.lsr, s/calls.lsr, s/loop.lsr, and what run.c still says */
int line_at(u32 pc);
void loops_out(void);
int line_now(void);
/* What `X.line` is for a promise that was rejected. */
#define IN_PROMISE -2
u64 throws(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
u64 lacks(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
/* s/errors.lsr and s/values.lsr. What was thrown, when it is C that has caught it, and names of properties for messages. */
IN u64 caught_now(void) { return s_caught(CAGE); }
IN void msg_name(u64 key, char *out, u32 room) { out[s_msg_name(CAGE, key, (u8 *)out, room - 1)] = 0; }
enum { H_ANY, H_NUM, H_STR };
IN u64 prim(u64 v, int hint) { return s_prim(CAGE, v, (u32)hint); }
IN u64 num(u64 v) { return isnum(v) ? v : s_num(CAGE, v); }
IN u64 numeric(u64 v) { return isnum(v) ? v : s_numeric(CAGE, v); }
IN u32 txt(u64 v) { return is_text_v(v) ? (u32)v : s_txt(CAGE, v); }
IN u64 to_obj(u64 v) { return s_to_obj(CAGE, v); }
IN bool loose(u64 a, u64 b) { return s_loose(CAGE, a, b); }
IN bool strict(u64 a, u64 b) { return s_strict(CAGE, a, b); }
/* Strict equality of what the analysis knows nothing about: only that can be big integers, which are the same if they are the same number. */
IN bool big_same(u64 a, u64 b) { return s_big_same(CAGE, a, b); }
ALWAYS bool obj_eq(u32 a, u32 b) { return a == b || (UNLIKELY(X.bigs) && big_same(REF(a), REF(b))); }
ALWAYS bool any_eq(u32 a, u32 b) { return ref_eq(a, b) || (UNLIKELY(X.bigs) && big_same(REF(a), REF(b))); }
ALWAYS bool val_eq(u64 a, u64 b) { return eq_vv(a, b) || (UNLIKELY(X.bigs) && big_same(a, b)); }
IN bool same_value(u64 a, u64 b) { return s_same_value(CAGE, a, b); }
/* Object.is(): most of what is not one and the same are two objects. */
FN bool is_same(u64 a, u64 b) { if (a == b) return true; if (is_ref(a) && is_ref(b) && HDR((u32)a) > 1 && HDR((u32)b) > 1 && !is_big(a)) return false; return same_value(a, b); }
IN u64 arith(int op, u64 a, u64 b) { return s_arith(CAGE, (u32)op, a, b); }
enum { A_ADD, A_SUB, A_MUL, A_DIV, A_MOD, A_POW, A_AND, A_OR, A_XOR, A_SHL, A_SHR, A_USHR };
IN u64 plus(u64 a, u64 b) { return s_plus(CAGE, a, b); }
IN bool truthy(u64 v) { return s_truthy(CAGE, v); }
u64 type_of(u64 v);
/* The header in a cache for what functions have from their prototypes. All those of the interpreter share one header, so
   their prototype is compared. */
#define OF_FUNCS (NONE - 1)
/* The header in a cache for what one built-in object has. No object gives NONE, OF_FUNCS or a header here, as references are
   multiples of 8, and neither do `undefined` and `null`, which are 0 and 1. */
#define ONLY(o) ((u32)(o) ^ 0xFFFFFFFDu)
/* What `typeof` gives by the header, where that is enough and it has been asked for before. */
extern u32 *TYPEOF;
IN u64 type_fast(u64 v) { if (is_ref(v)) { u32 t = TYPEOF[HDR((u32)v)]; if (LIKELY(t)) return REF(t); } return type_of(v); }
/* What compiled code tries before it asks. False if that does not work, and then nothing has happened. */
/* The same two for compiled code: the value, or HOLE if that did not work. */
SPARES u64 g_get(u64 o, u32 name, u32 at);
SPARES u64 g_geti(u64 o, u64 k);
SPARES u64 g_nth_more(u64 o, i64 i);
u64 q_fun(u32 fn, const u64 *caps);
/* Array.isArray for what is no proxy. */
ALWAYS bool txt_known(u64 v, u64 *x) { if (v <= NULLV || v >= TAGB || HDR((u32)v) >= 2) return false; *x = v; return true; }
ALWAYS bool int_known(u64 v, u64 *x) { f64 d = dbl(v); *x = VBOOL(isnum(v) && __builtin_fabs(d) <= 9007199254740991.0 && __builtin_trunc(d) == d); return true; }
/* Built-in functions that programs often call on values of any kind. Compiled code expects them by the name of the
   method. Each looks whether it is this function and has what it usually has, and else leaves all to `q_call`. */
#define KNOWN(f, i) ((f) == REF(IP(i)))
IN bool deep_soon(void) { return (char *)__builtin_frame_address(0) < X.stack; }
ALWAYS bool aimed_at(bool (*to)(u32, u64, u32, const u64 *, u64 *), u64 f, u64 self, u32 n, const u64 *a, u32 site, u64 *x) {
  u64 *v = X.vsp, y = UNDEFV; if (UNLIKELY(X.broken || v + n + 2 > VS_END || deep_soon())) return false;
  v[0] = f; v[1] = self; for (u32 i = 0; i < n; i++) v[2 + i] = a[i]; X.vsp = v + 2 + n;
  X.pc = P.sites[site].pc << 1 | 1; bool k = to((u32)f, self, n, v + 2, &y); X.vsp = v; *x = y; return k;
}
bool k_settled(u64 f, u64 self, u64 x);
bool k_protoof_slow(u64 x, u64 *y), k_isproto(u64 f, u64 self, u64 x, u64 *y);
bool is_fixed(u64 v, bool frozen);
/* `f.call(arguments, k)`: the parameters, `n` of them and at most ARGS_CUT, are followed by a list of the rest. */
#define ARGS_CUT 16
u64 args_cut(u64 call, u64 f, u64 k, u32 count, bool has, u32 n, const u64 *p, u32 kind);
bool q_cut(u64 call, u64 f, u64 k, u64 count, bool has, u32 n, const u64 *p, u32 made, u64 *x);
bool q_own_get(u64 o, u32 name, u32 at, u64 *x), q_own_set(u64 o, u32 name, u32 at, u64 x);
SPARES bool k_push_more(u32 r, u64 x, u64 *y);
SPARES bool k_at_more(u32 r, f64 d, u64 *y);
SPARES bool k_set_more(u32 r, u64 k, u64 x, u64 *y);
SPARES bool k_add_more(u32 r, u64 k, u64 *y);
ALWAYS bool k_push(u64 f, u64 a, u64 x, u64 *y) {
  if (!KNOWN(f, I_FPUSH) || !is_ref(a) || W.odd) return false;
  u32 r = (u32)a;
  if (LIKELY(HDR(r) == G_ARR)) { push_v(r, x); *y = bits((f64)LEN(r)); return true; }
  return k_push_more(r, x, y);
}
ALWAYS bool k_at(u64 f, u64 a, u64 i, u64 *y) {
  if (!KNOWN(f, I_FAT) || !is_ref(a) || !isnum(i)) return false;
  u32 r = (u32)a;
  if (LIKELY(HDR(r) == G_ARR)) { u32 n = LEN(r); f64 d = __builtin_trunc(dbl(i)); if (d < 0) d += n; if (!(d >= 0 && d < n)) return false; u64 x = WORD(ARR(r)->data, (u32)d); if (x == HOLE) return false; *y = x; return true; }
  return k_at_more(r, dbl(i), y);
}
ALWAYS bool map_like(u32 r, u32 g) { return HDR(r) == g || (HDR(r) >= KIND0 && WHAT(r) == KT[g].what); }
IN bool k_get(u64 f, u64 m, u64 k, u64 *y) {
  if (!is_ref(m) || !(KNOWN(f, I_FMGET) ? map_like((u32)m, G_MAP) : KNOWN(f, I_FWGET) && HDR((u32)m) == G_WMAP)) return false;
  i64 i = map_find_v((u32)m, k); *y = i < 0 ? UNDEFV : ENT((u32)m)[i].val; return true;
}
IN bool k_has(u64 f, u64 m, u64 k, u64 *y) {
  if (!is_ref(m) || !(KNOWN(f, I_FSHAS) ? map_like((u32)m, G_SET) : KNOWN(f, I_FMHAS) ? map_like((u32)m, G_MAP) : KNOWN(f, I_FWHAS) && HDR((u32)m) == G_WMAP)) return false;
  *y = VBOOL(map_find_v((u32)m, k) >= 0); return true;
}
IN bool k_set(u64 f, u64 m, u64 k, u64 x, u64 *y) {
  if (!KNOWN(f, I_FMSET) || !is_ref(m)) return false;
  u32 r = (u32)m;
  if (LIKELY(HDR(r) == G_MAP)) { k = key_v(k); map_put(r, map_find_v(r, k), k, x); *y = m; return true; }
  return k_set_more(r, k, x, y);
}
IN bool k_add(u64 f, u64 m, u64 k, u64 *y) {
  if (!KNOWN(f, I_FSADD) || !is_ref(m)) return false;
  u32 r = (u32)m;
  if (LIKELY(HDR(r) == G_SET)) { k = key_v(k); if (map_find_v(r, k) < 0) map_add(r, k, k); *y = m; return true; }
  return k_add_more(r, k, y);
}
ALWAYS bool k_keys_tab(u64 f, u64 v, u32 made, u64 *y, const struct Tab **tab) { bool is = KNOWN(f, I_FKEYS) && q_keys(v, made, true, y); *tab = is ? TAB : NULL; return is; }
ALWAYS bool q_forin_tab(u64 v, u32 made, u64 *y, const struct Tab **tab) { bool is = q_forin(v, made, true, y); *tab = is ? TAB : NULL; return is; }
ALWAYS bool k_keys(u64 f, u64 v, u32 made, bool shared, u64 *y) { return KNOWN(f, I_FKEYS) && q_keys(v, made, shared, y); }
ALWAYS bool k_protoof(u64 f, u64 x, u64 *y) {
  if (!KNOWN(f, I_FPROTOOF) || !is_obj(x)) return false;
  u32 r = (u32)x, h = HDR(r);
  if (LIKELY(h == G_OBJ)) { u32 p = PROTO(r); *y = p ? REF(p) : NULLV; return true; }
  const struct Kind *k = &KT[h];
  if (LIKELY(k->form != FORMED && k->mine && (k->what == K_REC || k->what == K_DICT || (k->what == K_ICE && k->row == 2)) && !k->id)) { *y = REF(IP(I_OBJECT)); return true; }
  if ((k->what == K_ARR && k->form != EXTRA) || k->what == K_ICE) { if (k->what == K_ICE && k->row != 3) return k_protoof_slow(x, y); *y = REF(IP(I_ARRAY)); return true; }
  return k_protoof_slow(x, y);
}
ALWAYS bool k_isfrozen(u64 f, u64 x, u64 *y) {
  if (!KNOWN(f, I_FISFROZEN)) return false;
  if (!is_obj(x)) { *y = VBOOL(1); return true; }
  u32 r = (u32)x, h = HDR(r);
  if (LIKELY(h == G_OBJ)) {
    if (XBITS(r) & X_FROZEN) { *y = VBOOL(1); return true; }
    if (!(MAP(r)->proto & F_NOEXT)) { *y = VBOOL(0); return true; }
    *y = VBOOL(is_fixed(x, true)); return true;
  }
  const struct Kind *k = &KT[h];
  if (UNLIKELY(k->what == K_SYM || k->what == K_BIG)) { *y = VBOOL(1); return true; }
  if (LIKELY(k->mine)) { *y = VBOOL(k->what == K_ICE); return true; }
  if (k->what == K_ARR && k->form == PLAIN) { *y = VBOOL(0); return true; }
  if (k->what == K_PROXY || k->what >= K_LAZY) return false;
  *y = VBOOL(is_fixed(x, true)); return true;
}
ALWAYS u32 flat_len(u32 r) { const struct Kind *k = KIND(r); return UNLIKELY(k->flat > 32) ? k->n : LEN(r); }
/* What is at a place that such an array has, or HOLE if that is not as simple. */
ALWAYS u64 flat_at(u32 r, u32 i) {
  const struct Kind *k = KIND(r); u8 f = k->flat & 31; if (UNLIKELY(k->flat == 33)) return a_get(r, i); u32 d = UNLIKELY(k->flat > 32) ? r + k->row : ARR(r)->data;
  return f == 1 + M_R ? REF(((u32 __attribute__((may_alias)) *)(H + d))[i]) : f == 1 + M_V ? WORD(d, i) : f == 1 + M_D ? bits(canon(((f64 __attribute__((may_alias)) *)(H + d))[i])) : HOLE;
}
/* Freezing what the program has made itself. Anything else goes the long way. */
bool q_freeze(u64 x), q_shown(u64 self, u64 name, u64 *x);
ALWAYS bool k_freeze(u64 f, u64 x, u32 site, u64 *y) {
  if (!KNOWN(f, I_FFREEZE)) return false;
  *y = x; if (!is_obj(x) || WHAT((u32)x) == K_ICE) return true;
  X.pc = P.sites[site].pc << 1 | 1; return q_freeze(x);
}
ALWAYS bool k_isnan(u64 f, u64 x, u64 *y) { if (!KNOWN(f, I_FISNAN)) return false; *y = VBOOL(isnum(x) && dbl(x) != dbl(x)); return true; }
ALWAYS bool k_pop(u64 f, u64 a, u64 *y) {
  if (!KNOWN(f, I_FPOP) || !is_ref(a) || W.odd) return false;
  u32 r = (u32)a, n; const struct Kind *k = KIND(r); if (HDR(r) != G_ARR && !(k->mine && k->what == K_ARR && k->flat && k->flat < 32)) return false;
  n = LEN(r); if (!n) { *y = UNDEFV; return true; }
  if (HDR(r) != G_ARR) { u64 z = flat_at(r, n - 1); if (z == HOLE || z == REF(2)) return false; LEN(r) = n - 1; *y = z; return true; }
  u64 x = WORD(ARR(r)->data, n - 1); if (x == HOLE) return false; LEN(r) = n - 1; *y = x; return true;
}
ALWAYS bool k_context(u64 f, u64 *y) { if (!KNOWN(f, I_FCONTEXT)) return false; *y = CONTEXT; return true; }
ALWAYS bool k_context_to(u64 f, u64 x, u64 *y) { if (!KNOWN(f, I_FCONTEXT)) return false; CONTEXT = is_object(x) ? x : UNDEFV; *y = UNDEFV; return true; }
ALWAYS bool k_isview(u64 f, u64 v, u64 *y) { if (!KNOWN(f, I_FISVIEW) || (is_obj(v) && KT[HDR((u32)v)].what >= K_LAZY)) return false; *y = VBOOL(is_obj(v) && (WHAT((u32)v) == K_TA || WHAT((u32)v) == K_VIEW)); return true; }
/* What a quick way gave does not fit: it is handed on as it is. */
ALWAYS bool as_it_is(u64 x) { if (!X.unwind) { X.result = x; X.unwind = 3; } return true; }
ALWAYS bool k_charat(u64 f, u64 s, u64 i, u64 *y) {
  if (!KNOWN(f, I_FCHARAT) || !is_text_v(s) || !isnum(i)) return false;
  f64 d = dbl(i); d = d != d ? 0 : __builtin_trunc(d);
  u32 r = (u32)s; *y = REF(d >= 0 && d < (f64)LEN(r) ? chr(unit(r, (i64)d)) : EMPTY); return true;
}
ALWAYS bool k_codeat(u64 f, u64 s, u64 i, u64 *y) {
  if (!is_ref(f) || f <= NULLV || HDR((u32)f) != G_NATIVE || NAT((u32)f)->fast != NF_CHARCODEAT || !is_text_v(s) || !isnum(i)) return false;
  f64 d = dbl(i); d = d != d ? 0 : __builtin_trunc(d);
  u32 r = (u32)s; if (!(d >= 0 && d < (f64)LEN(r))) return false; *y = bits((f64)unit(r, (i64)d)); return true;
}
ALWAYS bool k_exec(u64 f, u64 self, u64 s, u32 site, u64 *y) { if (!KNOWN(f, I_FEXEC)) return false; X.pc = P.sites[site].pc << 1 | 1; return q_exec(self, s, y); }
/* The same if nobody looks at what it gives. */
ALWAYS bool k_exec0(u64 f, u64 self, u64 s, u32 site, u64 *y) { if (!KNOWN(f, I_FEXEC)) return false; X.pc = P.sites[site].pc << 1 | 1; return q_test(self, s, y); }
ALWAYS bool k_test(u64 f, u64 self, u64 s, u32 site, u64 *y) { if (!KNOWN(f, I_FTEST)) return false; X.pc = P.sites[site].pc << 1 | 1; return q_test(self, s, y); }
/* String.prototype.replace with a regular expression. */
IN bool k_replace(u64 f, u64 s, u64 r, u64 w, u32 site, u64 *y) {
  if (!KNOWN(f, I_FREPLACE) || !is_ref(r) || !is_text_v(s) || !W.begun || deep_soon()) return false;
  if (WHAT((u32)r) == K_LAZY) r = REF(forward((u32)r)); // One that the program writes down.
  if (HDR((u32)r) != G_RE) return false;
  X.pc = P.sites[site].pc << 1 | 1; u64 y_ = UNDEFV; bool k = rx_direct(r, SY_REPLACE, 2, s, w, &y_); *y = y_; return k;
}
ALWAYS bool arr_known(u64 v, u64 *x) {
  if (!W.begun) return false;
  if (!is_ref(v)) { *x = VBOOL(false); return true; }
  u32 r = (u32)v; u8 w = WHAT(r);
  while (UNLIKELY(w == K_PROXY)) { if (!PROXY(r)->handler) return false; r = PROXY(r)->target; w = WHAT(r); }
  if (w >= K_PROXY && w != K_ICE) return false;
  *x = VBOOL(w == K_ARR || w == K_ROW || (w == K_ICE && KIND(r)->row == 3)); return true;
}
/* The same for an ordinary array, right where it happens. `top`: the highest place that compiled code can take. */
ALWAYS bool in_list(u64 t, u64 at) { return is_ref(t) && KT[HDR((u32)t)].flat && isnum(at); }
ALWAYS bool l_step(u64 t, u64 at, u32 site, f64 top, u64 *x) { if (LIKELY(in_list(t, at) && dbl(at) <= top)) { *x = at; return true; } return q_step(t, at, site, x); }
ALWAYS bool l_more(u64 t, u64 at, u64 *x) { if (LIKELY(in_list(t, at) && (dbl(at) < flat_len((u32)t) || WHAT((u32)t) != K_TA || !GONE((u32)t)))) { *x = VBOOL(dbl(at) < flat_len((u32)t)); return true; } return q_more(t, at, x); }
ALWAYS bool l_at(u64 t, u64 at, u32 made, u64 *x) {
  if (LIKELY(in_list(t, at) && dbl(at) < flat_len((u32)t))) { u64 y = flat_at((u32)t, (u32)dbl(at)); if (LIKELY(y != HOLE)) { *x = y; return true; } }
  return q_at(t, at, made, x);
}
ALWAYS bool l_next(u64 t, u64 at, f64 top, u32 fit, u64 *x) { if (LIKELY(in_list(t, at) && dbl(at) < top)) { *x = bits(dbl(at) + 1); return true; } u64 y; if (!q_next(t, at, &y) || !fits(y, fit)) return false; *x = y; return true; }
ALWAYS bool l_len(u64 o, u64 *x) { if (LIKELY(is_ref(o) && (HDR((u32)o) < 2 || KT[HDR((u32)o)].flat))) { *x = bits((f64)flat_len((u32)o)); return true; } return q_len(o, x); }
/* Whether a value is a number of those that compiled code expects somewhere. */
ALWAYS bool num_in(u64 v, f64 lo, f64 hi, bool whole, bool nz) { if (!isnum(v)) return false; f64 x = dbl(v); return x >= lo && x <= hi && (!whole || x == (f64)(i64)x) && (nz || v != 1ull << 63); }
bool q_set(u64 o, u32 name, u32 at, u64 x);
#ifdef COUNT
void left_at(void), quick_at(u32 site);
#define QUICK(n) quick_at(n);
#define LEFT left_at();
void stepped_at(void);
#define STEPPED stepped_at();
void called_at(u64 f, u32 site);
#define CALLED(f, site) called_at(f, site)
#else
#define LEFT
#define STEPPED
#define CALLED(f, site)
#define QUICK(n)
#endif
bool q_deli(u64 o, u64 k);
bool q_seti(u64 o, u64 k, u64 x);
bool q_cset(u64 c, u64 x);
/* This one can do anything, as it calls a function. False if it did not get to that. */
/* What is left of the arguments after the first ones. */
u64 rest_of(u32 n, const u64 *a, u32 from, u32 kind);
u64 args_from(u64 f, u64 l);
bool instance_of(u64 v, u64 c);
bool callable(u64 v);
bool is_ctor(u64 v);
u64 call(u64 f, u64 self, u32 n, const u64 *a, Mk m);
u64 call_c(u64 f, u64 self, u32 n, const u64 *a);
u64 construct(u64 f, u32 n, const u64 *a, u64 newt, Mk m);
enum { GEN_WAITING, GEN_RUNNING, GEN_DONE };
u64 run_fn(u32 fn, u32 env, u64 self, u32 n, const u64 *a);
bool deep(void);
IN bool fuel(void) { return !spend(1); }

/* ---- s/iter.lsr: going over things */
IN u32 it_new(u32 what, u32 map, u32 data, i64 pos) { return data ? s_it_new(CAGE, what, map, data, (u32)pos) : s_it_over(CAGE, map, what); }
IN i64 it_step(u32 t) { return s_it_step(CAGE, t); }
IN u64 it_entry(u32 t, i64 i, Mk m) { return s_it_entry(CAGE, t, (u32)i, (u64)m); }
IN u64 it_record(u64 it) { return s_it_record(CAGE, it); }
/* All of what the iterator gives that `f` makes for v. */
IN u32 list_with(u64 v, u64 f, Mk m) { return s_list_with(CAGE, v, f, (u64)m); }
/* An exception ends going over something. The iterator hears about it, and whatever that does, the exception goes on. */
IN void it_fail(u64 t) { s_it_fail(CAGE, t); }
IN u32 list_of(u64 v, Mk m) { return s_list_of(CAGE, v, (u64)m); }
/* The same for entries. Whoever is told must not keep what it gets: it can be the same list with other things in it the next time. */
IN void each_entry(u64 v, bool (*f)(u64 x, void *ctx), void *ctx) { s_each_entry(CAGE, v, (u64)f, (u64)ctx); }
IN void each_with(u64 v, u64 g, bool (*f)(u64 x, void *ctx), void *ctx) { s_each_with(CAGE, v, g, (u64)f, (u64)ctx); }
IN u64 each(u64 v, bool (*f)(u64 x, void *ctx), void *ctx) { s_for_each(CAGE, v, (u64)f, (u64)ctx); return UNDEFV; }
JS(ag_next);
u64 pair(u64 x, u64 y, Mk m);


/* ---- the library. Each part puts what it has on the objects that realm() has made. */
void init_object(void), init_function(void), init_array(void), init_string(void), init_number(void), init_map(void), init_json(void), init_regexp(void), init_date(void), init_promise(void), init_typed(void), init_console(void), init_iter(void), init_proxy(void), init_error(void), init_big(void);
#define KNOWN_ (const S_Asked *)P.known, P.nknown
_Static_assert(sizeof(struct Def) == sizeof(S_Def) && offsetof(struct Def, fn) == offsetof(S_Def, run) && offsetof(struct Def, fast) == offsetof(S_Def, fast) && sizeof(struct Known) == sizeof(S_Asked), "realm.lsr");
IN u32 nat(const struct Def *d, u64 x) { return s_nat(CAGE, (u64)d, d->fast, x); }
IN void defs(u32 obj, const struct Def *t, u32 n) { s_defs(CAGE, obj, (const S_Def *)t, n, (u64)t, KNOWN_); }
#define DEFS(obj, t) defs(obj, t, sizeof t / sizeof *t)
IN u32 ctor(const struct Def *d, u32 proto) { return s_ctor(CAGE, (const S_Def *)d, (u64)d, proto, KNOWN_); }
IN void constant(u32 obj, const char *name, u64 v, u32 flags) { s_constant(CAGE, obj, (const u8 *)name, strlen(name), v, flags); }
IN u32 word(const char *name) { return s_word(CAGE, (const u8 *)name, strlen(name)); }
/* An object that is only there to hold functions, such as Math. */
IN u32 space(const char *name, bool tag) { return s_space(CAGE, (const u8 *)name, strlen(name), tag, KNOWN_); }
/* What goes into the global object. */
IN void global(const char *name, u64 v) { s_global(CAGE, (const u8 *)name, strlen(name), v); }
/* The prototype of a value as a value. */
u64 proto_val(u64 v);
u64 apply_to(u64 f, u64 self, u64 list, Mk m);
/* The names of the properties that Object.keys gives. */
/* Takes over the properties of something that can be seen. */
u64 error_new(u32 which, const char *text);
/* What a value is called in a message. */
const char *show(u64 v);
/* The same for something that cannot be called, with what it is. */
const char *kind_of(u64 v);
/* The name of the class that something is of, as the constructor has it. */
void kinds(void);
void realm(void);
IN u32 sym_new(u32 text) { return s_sym_new(CAGE, text); }
/* A handful of registers, for which a call of memcpy takes longer than the copy. */
ALWAYS void regs_copy(u64 *d, const u64 *s, u32 n) { if (UNLIKELY(n > 32)) { memcpy(d, s, 8ull * n); return; } u32 i = 0; for (; i + 1 < n; i += 2) { vst1q_u64(d + i, vld1q_u64(s + i)); __asm__ volatile("" ::: ); } if (i < n) d[i] = s[i]; }
ALWAYS void regs_zero(u64 *d, u32 n) { if (UNLIKELY(n > 32)) { memset(d, 0, 8ull * n); return; } u32 i = 0; for (; i + 1 < n; i += 2) { vst1q_u64(d + i, vdupq_n_u64(0)); __asm__ volatile("" ::: ); } if (i < n) d[i] = 0; }
bool pr_check(void); ALWAYS bool pr_plain(void) { return LIKELY(PR_EPOCH == W.epoch) || pr_check(); }
ALWAYS bool pr_plain_val(u64 v) { if (UNLIKELY(!pr_plain())) return false; if (!is_ref(v) || (u32)v < 2) return true; u32 r = (u32)v; return LIKELY(HDR(r) != G_PROMISE || (!LEN(r) && PROTO(r) == IP(I_PROMISE))); }
u64 async_call(u32 s); JS(ag_next); u64 agen_next_direct(u64 self, u64 v);
ALWAYS u64 agen_next(u64 self, u64 v) { return agen_next_direct(self, v); }
u32 fn_proto(u32 r);
/* Runs everything that is left to do. Gives the exit code. */
int finish_up(void);
u64 later(u64 f, f64 ms, bool again, u32 n, const u64 *a); void timer_clear(f64 id); void timer_idle(f64 id, bool idle);
u64 big_from_u64(u64 x);
/* Methods of arrays, as typed arrays have them: the length is the real one, and no place is empty. */
JS(ar_at); JS(ar_every); JS(ar_find); JS(ar_findindex); JS(ar_findlast); JS(ar_findlastindex); JS(ar_each); JS(ar_includes); JS(ar_indexof); JS(ar_join); JS(ar_lastindexof); JS(ar_reduce); JS(ar_reduceright); JS(ar_some); JS(ar_keys); JS(ar_values); JS(ar_entries); JS(ar_locale);
JS(g_parseint);
JS(g_parsefloat);
u32 inspect(u64 v);
/* Says what went wrong if something did, and gives the exit code. */
int ended(void);
u32 re_new(u32 src, u32 flags, u32 proto), re_any(u32 src, u32 flags, u32 proto);
i64 len_of(u64 v);
/* The constructor for what a method makes: the usual one, or what the program has said. */
/* Copies of a buffer and of a view of one. */
/* Takes the memory from a buffer. */
void detach(u32 b);
u32 buf_of(u32 r);
u32 join(u64 o, i64 len, u32 sep);
/* Whether something is an array, also behind proxies. */
bool is_list(u64 v);
JS(op_string);
u32 sym_text(u64 y);
u64 each_in(u64 o, u64 f, u64 t, u64 it);
/* Text put together from the parts in a list. */
u32 cat_list(u32 l);
u32 str_of16(const u16 *p, u64 n);
i64 find(u32 s, u32 t, i64 from);
/* A function of the system's library for Unicode. */
void *icu(const char *name);
/* Adds what a replacement text stands for to a list. */
void expand(u32 l, u32 t, u32 s, i64 from, i64 to, u32 what, u32 ncaps, const u64 *caps, u64 named);
u64 at(u64 v, i64 i);
/* A name and a value, if x is a list with both of them, as nearly all entries are. */
IN bool entry_of(u64 x, u64 *k, u64 *y) {
  u32 r = (u32)x; if (!is_ref(x) || r < 2) return false;
  if (HDR(r) == G_ARR && LEN(r) > 1) { const u64 *l = &WORD(ARR(r)->data, 0); *k = l[0]; *y = l[1]; }
  else { r = body(x); if (!r || !is_arr(r) || a_len(r) < 2) return false; *k = a_get(r, 0); *y = a_get(r, 1); }
  return *k != HOLE && *y != HOLE;
}
/* How much room something that is filled from v needs. Only a guess. */
IN u32 about(u64 v) {
  u32 r = body(v), n; if (!r) return is_ref(v) && (u32)v > 1 && LEN((u32)v) < 64 ? LEN((u32)v) : 4;
  switch (WHAT(r)) { case K_ARR: case K_ROW: n = a_len(r); break; case K_MAP: case K_SET: n = MAP(r)->live; break; case K_IT: n = MAP(IT(r)->map)->live; break; default: n = 4; }
  return n < 4 ? 4 : n < 4096 ? n : 4096;
}
/* What an empty place of an array reads as. */
IN u64 hole_at(u64 v, i64 i) { return LIKELY(!W.odd) ? UNDEFV : at(v, i); }
f64 date_now(void);
/* The time in a Date, and how it is written in ISO form. */
f64 date_time(u32 r);
u32 date_iso(f64 t);
JS(next_tick);
#define NUM(i) ({ u64 x_ = ARG(i); if (UNLIKELY(!isnum(x_))) { x_ = num(x_); FAIL; } dbl(x_); })
#define TEXT(i) ({ u32 s_ = txt(ARG(i)); FAIL; s_; })
#define THROW_TYPE(...) return throws("TypeError: " __VA_ARGS__)
#define THROW_RANGE(...) return throws("RangeError: " __VA_ARGS__)

/* Whether a value is what a place in the program stands for, such as a built-in function: that place or the thing itself. */
IN bool stands_for(u32 r, u64 v) { return v == REF(r) || (LEN(r) && v == REF(LEN(r))); }
/* A property of something unknown. Nearly always it is an object with a list of properties that has this one where the
   last such object had it. */
IN u64 g_read(u64 o, u32 name, u32 at) {
#ifndef COUNT
  if (LIKELY(is_ref(o) && DICTS[HDR((u32)o)])) { u32 r = (u32)o, i = W.cache[at].at; if (LIKELY(i < LEN(r) && (ENT(r)[i].key & ~FL(F_RO | F_HID | F_FIX)) == REF(name))) return ENT(r)[i].val; }
#endif
  return g_get(o, name, at);
}
/* Whether a name is still there when its turn comes in `for (name in v)`. */
IN bool still_at(u64 v, u64 name, u64 *x) {
#ifndef COUNT
  if (LIKELY(is_ref(v) && is_ref(name) && DICTS[HDR((u32)v)]) && LIKELY(near(ENT((u32)v), LEN((u32)v), name) >= 0)) { *x = VBOOL(1); return true; }
#endif
  return q_still(v, name, x);
}
/* The same for a name that is only known when it runs. */
IN u64 g_read_at(u64 o, u64 k) {
#ifndef COUNT
  if (LIKELY(is_ref(o) && is_ref(k) && DICTS[HDR((u32)o)])) { i64 i = near(ENT((u32)o), LEN((u32)o), k); if (LIKELY(i >= 0)) return ENT((u32)o)[i].val; }
#endif
  return g_geti(o, k);
}
/* The same for a place that is a whole number. */
IN u64 g_nth(u64 o, i64 i) {
#ifndef COUNT
  if (LIKELY(is_ref(o)) && LIKELY(HDR((u32)o) == G_ARR) && LIKELY((u64)i < LEN((u32)o))) { u64 x = WORD(ARR((u32)o)->data, (u32)i); if (LIKELY(x != HOLE)) return x; }
#endif
  return g_nth_more(o, i);
}
/* The same for the name number `i` of a list that says where they are. */
IN u64 nth_g_read_at(u64 o, u64 k, const struct Tab *t, i64 i) {
  if (LIKELY(t && is_ref(o)) && LIKELY(HDR((u32)o) == t->hdr && (u64)i < t->n)) {
    const struct Pos p = t->at[i]; u32 r = (u32)o;
    if (LIKELY(H[r + p.rank])) {
      if (LIKELY(p.mem == M_V)) return *(any64 *)(H + r + p.off);
      if (LIKELY(p.mem == M_R)) return REF(*(u32 __attribute__((may_alias)) *)(H + r + p.off));
    }
  }
  return g_read_at(o, k);
}
/* A property of something built in, such as Number.isSafeInteger. Anything that changes one of those changes the epoch. No
   header looks like what is noted here. */
u64 n_get(u64 o, u32 name, u32 at);
IN u64 n_read(u64 o, u32 name, u32 at) {
#ifndef COUNT
  if (LIKELY(W.cache)) { const struct Cache *c = &W.cache[at]; if (LIKELY(c->hdr == ONLY(o) && c->epoch == W.epoch)) return c->val; }
#endif
  return n_get(o, name, at);
}
/* Binary data, where a training run has noted which kind it was. What is as expected is read and written right here, and
   everything else is left to what follows. `own`: the header that the program itself has for such an array. The memory
   that a buffer has given away has the length 0. */
ALWAYS u32 b_size(u32 t) { return t < 3 ? 1 : t < 5 ? 2 : t < 8 ? 4 : 8; }
ALWAYS f64 b_load(const u8 *p, u32 t, bool swap) {
  if (t == 0) return (i8)*p;
  if (t < 3) return *p;
  if (t < 5) { u16 x; memcpy(&x, p, 2); if (swap) x = __builtin_bswap16(x); return t == 3 ? (f64)(i16)x : (f64)x; }
  if (t < 8) { u32 x; memcpy(&x, p, 4); if (swap) x = __builtin_bswap32(x); if (t == 7) { f32 y; memcpy(&y, &x, 4); return canon(y); } return t == 5 ? (f64)(i32)x : (f64)x; }
  u64 x; memcpy(&x, p, 8); if (swap) x = __builtin_bswap64(x); f64 y; memcpy(&y, &x, 8); return canon(y);
}
ALWAYS void b_store(u8 *p, u32 t, bool swap, bool whole, i64 n, f64 d) {
  if (t < 7) {
    u32 x = whole ? (u32)n : (u32)toi32(d);
    if (t < 3) *p = (u8)x; else if (t < 5) { u16 y = (u16)x; if (swap) y = __builtin_bswap16(y); memcpy(p, &y, 2); } else { if (swap) x = __builtin_bswap32(x); memcpy(p, &x, 4); }
  } else if (t == 7) { f32 y = whole ? (f32)n : (f32)d; u32 x; memcpy(&x, &y, 4); if (swap) x = __builtin_bswap32(x); memcpy(p, &x, 4); }
  else { f64 y = whole ? (f64)n : canon(d); u64 x; memcpy(&x, &y, 8); if (swap) x = __builtin_bswap64(x); memcpy(p, &x, 8); }
}
/* An object that still has its elements where arrays of bytes have them. */
ALWAYS bool is_bytes(u32 r) { const struct Kind *k = KIND(r); return k->what == K_TA && TASIZE[k->sub] == 1; }
ALWAYS bool b_is(u64 o, u32 t, u32 own) { return is_ref(o) && (HDR((u32)o) == G_TA0 + t || HDR((u32)o) == own); }
ALWAYS bool b_at(u64 o, u32 t, u32 own, i64 i, u64 *x) {
  if (!b_is(o, t, own) || (u64)i >= LEN((u32)o)) return false;
  *x = bits(b_load(H + TA((u32)o)->data + i * b_size(t), t, false)); return true;
}
ALWAYS bool b_put(u64 o, u32 t, u32 own, i64 i, bool whole, i64 n, f64 d, u64 *x) {
  if (!b_is(o, t, own) || (u64)i >= LEN((u32)o)) return false;
  b_store(H + TA((u32)o)->data + i * b_size(t), t, false, whole, n, d); *x = UNDEFV; return true;
}
ALWAYS bool b_bytes(u64 o, u32 t, u32 own, u64 *x) {
  if (!is_ref(o) || W.bin != W.epoch) return false;
  u32 r = (u32)o, h = HDR(r);
  if (h == (t == 12 ? G_VIEW : G_TA0 + t)) { if (VIEW(r)->props || !VIEW(r)->data) return false; } else if (h != own) return false;
  *x = bits((f64)LEN(r) * (t == 12 ? 1 : b_size(t))); return true;
}
/* The method of a DataView with this number. */
SPARES bool bin_look(void);
ALWAYS bool b_method(u64 o, u32 k, u64 *x) {
  if (!is_ref(o) || HDR((u32)o) != G_VIEW || VIEW((u32)o)->props || (UNLIKELY(W.bin != W.epoch) && !bin_look())) return false;
  *x = REF(IP(I_DV0 + k)); return true;
}
ALWAYS bool b_view(u64 f, u64 o, u32 method, i64 i, u32 size) { return f == REF(IP(I_DV0 + method)) && is_ref(o) && HDR((u32)o) == G_VIEW && (u64)i < LEN((u32)o) && (u64)i + size <= LEN((u32)o); }
ALWAYS bool b_get(u64 f, u64 o, u32 t, i64 i, bool swap, u64 *x) {
  if (!b_view(f, o, t * 2, i, b_size(t))) return false;
  *x = bits(b_load(H + VIEW((u32)o)->data + i, t, swap)); return true;
}
ALWAYS bool b_set(u64 f, u64 o, u32 t, i64 i, bool swap, bool whole, i64 n, f64 d, u64 *x) {
  if (!b_view(f, o, t * 2 + 1, i, b_size(t))) return false;
  b_store(H + VIEW((u32)o)->data + i, t, swap, whole, n, d); *x = UNDEFV; return true;
}
