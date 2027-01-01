/* What compiled code and the interpreter have to agree on. The compiler writes the tables that these describe. */
enum { M_Z, M_I32, M_U32, M_I64, M_D, M_N, M_B, M_R, M_V, M_H, /* a small integer, or null, or undefined */ M_O, M_U, /* a place in the heap, or 2 where an array has a gap */ M_G };
/* What an object is, whoever made it. K_LAZY and K_FWD are places that stand for an object that is somewhere else. K_ICE is a record that has been
   frozen: all it has is still where it was, and nobody writes there. For whoever only reads that's enough (as_was() and own()). For all others it is
   a place like the other two (dictionaries and arrays too): body() gives them an ordinary object that is frozen, which is made then. */
enum {
  K_TEXT, K_DICT, K_REC, K_ARR, K_ROW, K_FUNC, K_NATIVE, K_BOUND, K_CLASS, K_CELL, K_MAP, K_SET, K_IT, K_AIT, K_TA, K_VIEW, K_BUF, K_RE, K_SYM, K_BIG,
  K_PROXY, K_INNER, K_LAZY, K_FWD, K_ICE
};
/* The headers of the objects that only the interpreter makes. Those of the program's own kinds start at KIND0. */
enum {
  G_TEXT8, G_TEXT16, G_FWD, G_FWDT,
  G_OBJ, G_ARGS, G_DATE, G_PROMISE, G_GEN, G_OTHER, G_ERROR, G_BOX, G_EXTRA,
  G_ARR, G_ARRX, G_FUNC, G_NATIVE, G_BOUND, G_CELL, G_MAP, G_SET, G_WMAP, G_WSET, G_IT0, G_IT1, G_IT2, G_AIT, G_SYM, G_RE, G_BIG, G_PROXY,
  G_PAIR, G_GSTATE, G_PSTATE, G_ITREC, G_BUF, G_VIEW, G_TA0, G_TA11 = G_TA0 + 11, G_GROW,
  G_ITX0, G_ITX1, G_ITX2, G_AITX, // the same as G_IT0 to G_AIT, once they have properties of their own or another prototype
  KIND0 = 64
};
_Static_assert(G_BIG == 29, "BIG in image.rs, KEY_BIG in maps.h");
/* What the analysis found out about a value: which kinds it can be, a range for numbers, which objects, and the text
   if there is only one. The first one is for places that can hold anything. */
struct Fit { u8 bits, num; u16 n; u32 objs, text; f64 lo, hi; };
/* A property of a record, a place in a row, a static property or a captured variable. `known`: the value, if it is
   not stored because it is always the same. `rank`: where the object notes when it got the property, or 0 if it does
   not. There the number is 0 for a property that it does not have. */
struct GAt { const void *at; u64 known; u8 what; };
struct Slot { u32 name, off, fit; u8 mem, absent; u16 rank; u64 known; };
/* A kind of object, found by its header. `mine`: whether the program's analysis knows it. `id`: which function, class
   or built-in object it is; for records and dictionaries the prototype: 0 for that of all objects, or one more than
   the class. */
/* 3 is the same, and some copies of functions do not look, which is the end of those if one takes another form.
   `mine` is 2 if compiled code looks at the header each time: then the object can take on another form at any time, and
   its header becomes that of the same kind in the second part of the table, or in the third for an array with more than
   elements and for a record that is frozen. */
struct Kind { u8 what, mem, sub, mine; u32 n, slots, fit, key, size, id; u64 known; u8 form, flat; u16 row; };
/* `flat`: 1 more than what the elements are kept as, for an array that has nothing but those and is as long as it says; 32 more for a row, whose elements begin at `row`,
   and only 33 for one that does not keep them all in the same way: a_get() knows. */
/* The forms of an array that can hold anything: with nothing else, and with a dictionary for the rest. */
enum { PLAIN = 1, EXTRA = 2, TABLE = 3 };
#define P_BARE 0xFFFFFFFFu
#define P_ERR 0xFFFFFFFEu
/* A compiled copy of a function: how to call it with values, what it expects of `this` and each argument, and how many
   globals have to be set. */
struct Clone { u64 (*run)(u32 env, u64 self, u32 n, const u64 *a); u32 fits, need; };
/* A function: where its code starts, how many registers it needs, how many values it captures, its name, the number of
   arguments it says it expects, and what sort of function it is. The rest is for functions that are compiled as well:
   the header and the place of the closure, what it captures, and the compiled copies. */
struct Fn { u32 entry, nregs, ncaps, name, length, sort, hdr, cell, caps, clones, nclones, nparams, env;
  /* Where a call of the interpreter goes in. `copies`: all bits set if the function has registers of its own beside the arguments, 0 if they are its first registers. */
  u32 start, copies, pad; };
enum { S_ARROW = 1, S_METHOD = 2, S_CLASS = 4, S_DERIVED = 8, S_GEN = 16, S_ASYNC = 32, S_NEWT = 64, S_FIELDS = 128, S_HOME = 256 };
/* A class: its constructor and its methods, and for a class that the analysis knows the header of what it makes. */
/* `brand`: the name of the sign that its objects have if it has private methods, or 0. `private`: it has private names at all. */
struct Class { u32 ctor, methods, n, cell, inst, brand, private; };
/* What a training run found on the prototype of a function that is used as a class: the name, the value, unless that can be
   anything, and whether it only came after the first object. */
/* `any`: 1: whatever it is, 2: a getter or setter. */
struct Held { u32 name; u8 any, late; u64 val; };
/* A method. `key`: its name, or which of the values that come with the class it is. */
struct Method { u32 key, fn, kind, fixed, computed, caps; };
/* Where an exception goes that comes up between two places in the code. */
struct Handler { u32 from, to, pc; };
/* A built-in object that compiled code knows: its full name and its place. */
struct Known { char name[60]; u32 cell; };
/* The kinds that the analysis gave to what a place in the program makes, 0 where there is none. `from`: what an
   iterator made there goes over. */
/* `re`: a regular expression that the program makes once, which is there from the start. */
struct Made { u32 arr, pair, lit, map, set, it[3], sym, cell, from, re; };
/* A place where compiled code hands over: where the interpreter goes on, the registers for the values put aside, and
   what the caller expects back. `nregs`: how many registers there are, which for a single operation are its own. */
struct Site { u32 fn, pc, regs, ret; u16 n, nogc; u32 nregs; };
/* A generator or an asynchronous function that is not running: where it goes on, and all its registers. `at`: one more than
   the place in the table of those where compiled code can go on, or 0 if that is not known. */
struct GState { u32 hdr, nregs, fn, pc; u32 state, kind, obj, queue, at, pad; u64 regs[]; };
#define GS(r) ((struct GState *)(H + (r)))
enum { GO_NEXT, GO_THROW, GO_RETURN };
/* What compiled code has the interpreter do with an iterator. */
enum { IT_NEXT, IT_RETURN, IT_THROW, IT_REC, IT_ASYNC };
/* A place where compiled code can go on with a generator: where that is in the bytecode, the label in the C function, which
   registers it takes, what has to be in them, and how many globals have to be set. */
struct Go { u32 pc, at; u64 (*run)(u32 gs, u64 sent, u32 mode, u32 at); u32 regs, fits, n, need; };
/* The same for the head of a loop: compiled code can go on there with the registers of the interpreter. */
struct Loop { u32 pc, at; u64 (*run)(u64 *R, u32 at); u32 regs, fits, n, need; };
/* What a place in the code found the last time. */
struct Cache { u32 hdr, at, proto, epoch; u64 val; };

/* The program as the interpreter sees it. */
/* What a program was compiled with. After it come the names of the variables of the environment that it may see. */
/* `secret`: whether the program has private names at all. */
struct Policy { u32 may, open, memory, ms; u64 fuel, secret; };
struct Prog {
  const struct Policy *policy;
  const u16 *code; const u64 *ks; const u32 (*lines)[2]; const struct Fn *fns; const struct Class *classes; const struct Method *methods; const struct Handler *handlers; const u32 *templates, *strings, *gnames; const u8 *lexical;
  u32 ncode, nks, nlines, nfns, nclass, nhandlers, ntemplates, nstrings, nglob, ncache, low;
  /* From here on only for programs with compiled code. */
  const struct Kind *kinds; const struct Fit *fits; const u32 *fitobjs, *fitlists; const struct Slot *slots; const struct Made *made; const struct Site *sites; const u16 *regs; const struct Clone *clones; const struct Known *known; const u32 *globs, *order;
  u32 nkinds, nknown, norder;
#ifdef LOSSES
  /* What each kind is called, which is the same in every build. */
  const char *const *kindtags;
#endif
  u64 (*glob_get)(u32); void (*glob_set)(u32, u64); u8 *gset; const i32 *parent; u64 *save;
  /* Globals that compiled code asks about first, and whether each has something in it that it cannot use. */
  const u8 *gsoft; u8 *gloose;
  /* Where the variables are that some function only returns, by number, or NULL if there are none. `what`: 0 for all others,
     1 for one that is always the same, 2 for an object and 3 for anything. */
  const struct GAt *gat;
  /* For each thing to fit a bit for every header: set once a value with that header has fitted, if that says it all. */
  u8 **fitmap;
  /* The same for those that compiled code looks at itself, with one word for 64 of them and each header, and which bit each has. */
  const u16 *fitbit; u64 *fitted; u32 nheads;
  /* Names of global variables that compiled code takes to be what they are at the start. */
  const u32 *taken; u32 ntaken;
  /* Names that the program may put on built-in objects, as compiled code never says itself what those are. */
  const u32 *added; u32 nadded;
  // Names that the program puts on the prototype of a class later: the class, the name or 0 for symbols, and whether it can be more
  // than a value.
  const u32 *lates; u32 nlates;
  /* Regular expressions that are compiled, by their text. */
  const struct RxC *rxs; u32 nrxs;
  /* Symbols that the program asks for by a name. */
  const u32 *shared; u32 nshared;
  /* Where compiled code can go on with generators, in the order of the bytecode. */
  const struct Go *gos; u32 ngos; const struct Loop *loops; u32 nloops;
  /* For functions that are used as classes: what is on each prototype and where that starts, the parent, whether there can
     be objects by now, and whether each of those properties is as expected. */
  const struct Held *held; const u32 *heldat; const i32 *over; u8 *live, *isheld;
  /* For each function what does compiled() for it, or NULL if it has no compiled copy. */
  bool (*const *aims)(u32 env, u64 self, u32 n, const u64 *a, u64 *out);
  /* Names in enumerations that the compiler has put the values of where they are used. */
  const u32 *enums; u32 nenums;
};

/* Regular expressions that the compiler writes as C (s/matchers_c.lsr). Each looks for a match from `pos` on, or only there
   if `here`, and fills in where that and its groups start and end. */
typedef bool (*RxFn)(const void *t, i32 n, i32 pos, bool here, i32 *out);
struct RxC { const char *flags; const u16 *src; u32 n; RxFn f8, f16; };
/* What a matcher can go back to: a place in the expression, and what was the case there. */
struct Bt { u32 pc; i32 a, b; };
extern struct Bt *BT; extern u32 BTN;
void bt_grow(void); bool bt_more(void);
/* There is no fuel or time left. */
__attribute__((cold)) bool rx_over(void);
i32 rx_next(const u8 *sets, const u8 *t, i32 pos, i32 n);
bool rx_in(const u32 *r, u32 n, u32 c);
/* Where a piece of text is next, or -1. */
i32 rx_lit0(const u8 *t, i32 n, i32 from, const u8 *l, i32 k);
i32 rx_lit1(const u16 *t, i32 n, i32 from, const u16 *l, i32 k);
bool same_letter(u32 a, u32 b, bool u);
IN bool rx_word(u32 c, bool more) { return c < 128 ? (c | 32) - 'a' < 26 || c - '0' < 10 || c == '_' : more && (c == 0x17F || c == 0x212A); }
#define RX_LINE(c) ({ u32 c_ = (c); c_ == 10 || c_ == 13 || c_ == 0x2028 || c_ == 0x2029; })
#define RX_TWO(p) ((t[p] & 0xFC00) == 0xD800 && (p) + 1 < n && (t[(p) + 1] & 0xFC00) == 0xDC00)
#define RX_POINT(p) (0x10000u + ((t[p] & 1023u) << 10) + (t[(p) + 1] & 1023u))
#define RX_BACK(q, low) ((q) - 2 >= (low) && (t[(q) - 1] & 0xFC00) == 0xDC00 && (t[(q) - 2] & 0xFC00) == 0xD800 ? 2 : 1)
