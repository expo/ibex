/* Native doors and registration for s/methods.lsr and s/reflect.lsr. */
#include "vm.h"
#include "doors.h"

/* Fixed arities can pass values in registers. Only the variadic doors need args_in. */
#define VIA(name, target, ...) static JS(name) { return s_##target(CAGE, ##__VA_ARGS__); }
#define ONE(name) VIA(name, name, ARG(0))
#define SELF(name) VIA(name, name, self)
#define MADE_ARG ARG(0), (u64)m

_Static_assert(sizeof(struct Prop) == sizeof(S_Own) && offsetof(struct Prop, flags) == offsetof(S_Own, flags), "property layout");
u64 proto_val(u64 x) { return s_proto_val(CAGE, x); }
u64 apply_to(u64 f, u64 self, u64 l, Mk m) { return s_apply_to(CAGE, f, self, l, (u64)m); }
u32 sym_text(u64 y) { return s_sym_text(CAGE, y); }
u64 error_new(u32 which, const char *text) { return s_error_new(CAGE, which, (const u8 *)text, (u32)strlen(text)); }

VIA(c_object, c_object, MADE_ARG)
static JS(o_assign) { u32 at = args_in(n, a); FAIL; return s_o_assign(CAGE, at, n); }
VIA(o_create, o_create, ARG(0), ARG(1), (u64)m)
VIA(o_define, o_define, ARG(0), ARG(1), ARG(2))
VIA(o_defines, o_defines, ARG(0), ARG(1))
VIA(o_desc, o_desc, ARG(0), ARG(1), false) VIA(o_hasown, o_desc, ARG(0), ARG(1), true)
ONE(o_descs)
VIA(o_names, names, ARG(0), false, (u64)m) VIA(o_symbols, names, ARG(0), true, (u64)m)
VIA(o_keys, listed, ARG(0), S_BY_NAME, (u64)m)
VIA(o_values, listed, ARG(0), S_BY_VALUE, (u64)m)
VIA(o_entries, listed, ARG(0), S_BY_PAIR, (u64)m)
VIA(o_from, o_from, MADE_ARG) VIA(o_group, o_group, ARG(0), ARG(1))
VIA(o_proto, proto_val, ARG(0)) VIA(o_setproto, o_setproto, ARG(0), ARG(1), false)
VIA(o_is, o_is, ARG(0), ARG(1))
VIA(o_prevent, integrity, ARG(0), 0, false) VIA(o_isextensible, integrity, ARG(0), 0, true)
VIA(o_seal, integrity, ARG(0), 1, false) VIA(o_issealed, integrity, ARG(0), 1, true)
VIA(o_freeze, integrity, ARG(0), 2, false) VIA(o_isfrozen, integrity, ARG(0), 2, true)
VIA(op_has, op_has, self, ARG(0), false) VIA(op_shown, op_has, self, ARG(0), true)
VIA(op_isproto, op_isproto, self, ARG(0))
JS(op_string) { return s_op_string(CAGE, self); }
SELF(op_locale) SELF(op_value)
/* For as_plain in s/asks.lsr: these two functions are only known here. */
__attribute__((visibility("hidden"))) bool ask_usual_text(const S_Cage *m, u32 value, u32 text) { return HDR(value) == G_NATIVE && NAT(value)->def->fn == op_value && HDR(text) == G_NATIVE && NAT(text)->def->fn == op_string; }
VIA(op_getproto, proto_val, self) VIA(op_setproto, o_setproto, self, ARG(0), true)
VIA(op_defget, def_acc, self, ARG(0), ARG(1), false) VIA(op_defset, def_acc, self, ARG(0), ARG(1), true)
VIA(op_lookget, look_acc, self, ARG(0), false) VIA(op_lookset, look_acc, self, ARG(0), true)
static inline bool answered(u64 v, u64 *y) { if (v == HOLE) return false; *y = v; return true; }
bool k_protoof_slow(u64 x, u64 *y) { return answered(s_protoof_slow(CAGE, x), y); }
bool k_isproto(u64 f, u64 self, u64 x, u64 *y) {
  /* Native function pointers can only be compared in C. */
  u32 r = W.begun && is_object(f) ? body(f) : 0;
  return r && WHAT(r) == K_NATIVE && NAT(r)->def->fn == op_isproto && answered(s_isproto(CAGE, self, x), y);
}
void init_object(void) {
  static const struct Def c = { "Object", c_object, 1, D_CTOR }, s[] = {
    { "assign", o_assign, 2 }, { "create", o_create, 2 }, { "defineProperties", o_defines, 2 }, { "defineProperty", o_define, 3 }, { "entries", o_entries, 1 }, { "freeze", o_freeze, 1, D_FN, Q_ARG }, { "fromEntries", o_from, 1 },
    { "getOwnPropertyDescriptor", o_desc, 2 }, { "getOwnPropertyDescriptors", o_descs, 1 }, { "getOwnPropertyNames", o_names, 1 }, { "getOwnPropertySymbols", o_symbols, 1 }, { "getPrototypeOf", o_proto, 1, D_FN, Q_ARG }, { "groupBy", o_group, 2 },
    { "hasOwn", o_hasown, 2 }, { "is", o_is, 2 }, { "isExtensible", o_isextensible, 1, D_FN, Q_ARG }, { "isFrozen", o_isfrozen, 1, D_FN, Q_ARG }, { "isSealed", o_issealed, 1, D_FN, Q_ARG }, { "keys", o_keys, 1 }, { "preventExtensions", o_prevent, 1, D_FN, Q_ARG }, { "seal", o_seal, 1, D_FN, Q_ARG },
    { "setPrototypeOf", o_setproto, 2 }, { "values", o_values, 1 } }, p[] = {
    { "__defineGetter__", op_defget, 2 }, { "__defineSetter__", op_defset, 2 }, { "hasOwnProperty", op_has, 1, D_FN, Q_OWN, NF_HASOWN }, { "__lookupGetter__", op_lookget, 1 }, { "__lookupSetter__", op_lookset, 1 }, { "isPrototypeOf", op_isproto, 1 },
    { "propertyIsEnumerable", op_shown, 1, D_FN, Q_SELF }, { "toString", op_string, 0 }, { "valueOf", op_value, 0 }, { "__proto__", op_getproto, 0, D_GET }, { "__proto__", op_setproto, 1, D_SET }, { "toLocaleString", op_locale, 0 } };
  u32 r = ctor(&c, IP(I_OBJECT)); W.i[I_COBJECT] = r;
  DEFS(r, s); W.i[I_FKEYS] = (u32)get(REF(r), REF(word("keys"))); W.i[I_FIS] = (u32)get(REF(r), REF(word("is"))); W.i[I_FPROTOOF] = (u32)get(REF(r), REF(word("getPrototypeOf"))); W.i[I_FISFROZEN] = (u32)get(REF(r), REF(word("isFrozen"))); DEFS(IP(I_OBJECT), p); W.i[I_FHASOWN] = (u32)get(REF(IP(I_OBJECT)), REF(word("hasOwnProperty")));
  W.i[I_FSHOWN] = (u32)get(REF(IP(I_OBJECT)), REF(word("propertyIsEnumerable"))); W.i[I_FFREEZE] = (u32)get(REF(r), REF(word("freeze")));
}

VIA(c_function, c_function) DOOR(f_call) DOOR(f_bind)
VIA(f_apply, f_apply, self, ARG(0), ARG(1), (u64)m)
SELF(f_string) VIA(f_hasinstance, f_hasinstance, self, ARG(0))
void init_function(void) {
  static const struct Def c = { "Function", c_function, 1, D_CTOR }, p[] = { { "apply", f_apply, 2, D_FN, Q_APPLY, NF_APPLY }, { "bind", f_bind, 1 }, { "call", f_call, 1, D_FN, Q_CALL, NF_CALL }, { "toString", f_string, 0 } };
  static const struct Def h = { "@@hasInstance", f_hasinstance, 1 };
  u32 r = ctor(&c, IP(I_FUNCTION)); DEFS(IP(I_FUNCTION), p); W.i[I_FCALL] = (u32)get(REF(IP(I_FUNCTION)), REF(word("call")));
  W.i[I_FHASINSTANCE] = nat(&h, UNDEFV);
  constant(IP(I_FUNCTION), "@@hasInstance", REF(IP(I_FHASINSTANCE)), F_RO | F_HID | F_FIX);
  u32 d = extras(IP(I_FUNCTION)), t = IP(I_FTHROWER); W.i[I_PTHROWER] = pair_new(REF(t), REF(t)); make_fixed(REF(t), true);
  d_put(d, TV(caller) | FL(F_HID | F_ACC), REF(pair_new(REF(t), REF(t)))); d_put(d, TV(arguments) | FL(F_HID | F_ACC), REF(pair_new(REF(t), REF(t))));
  // The other sorts of functions have a constructor too, but no name for it.
  static const struct { struct Def d; u8 fn, gen; } k[] = { { { "GeneratorFunction", c_function, 1, D_CTOR }, I_GENFUNCTION, I_GENERATOR }, { { "AsyncFunction", c_function, 1, D_CTOR }, I_ASYNCFUNCTION, 0 }, { { "AsyncGeneratorFunction", c_function, 1, D_CTOR }, I_ASYNCGENFUNCTION, I_ASYNCGENERATOR } };
  for (int i = 0; i < 3; i++) {
    u32 f = nat(&k[i].d, UNDEFV), x = extras(f), o = IP(k[i].fn);
    MAP(x)->proto = r; d_put(x, TV(prototype) | FL(F_RO | F_HID | F_FIX), REF(o));
    d_put(o, TV(constructor) | FL(F_RO | F_HID), REF(f)); constant(o, "@@toStringTag", REF(word(k[i].d.name)), F_RO | F_HID);
    if (k[i].gen) { d_put(o, TV(prototype) | FL(F_RO | F_HID), REF(IP(k[i].gen))); d_put(IP(k[i].gen), TV(constructor) | FL(F_RO | F_HID), REF(o)); }
  }
  (void)r;
}

VIA(c_symbol, c_symbol, MADE_ARG) ONE(sym_for) ONE(sym_keyfor)
VIA(sym_value, symbol_method, self, 0) VIA(sym_desc, symbol_method, self, 1) VIA(sym_string, symbol_method, self, 2)
VIA(sym_primitive, symbol_method, self, 3)
void init_symbol(void) {
  static const struct Def c = { "Symbol", c_symbol, 0, D_CTOR }, s[] = { { "for", sym_for, 1 }, { "keyFor", sym_keyfor, 1 } }, p[] = { { "toString", sym_string, 0 }, { "valueOf", sym_value, 0 }, { "description", sym_desc, 0, D_GET } }, prim_[] = { { "@@toPrimitive", sym_primitive, 1 } };
  static const char *const names[] = { "iterator", "asyncIterator", "hasInstance", "toPrimitive", "toStringTag", "species", "unscopables", "isConcatSpreadable", "match", "matchAll", "replace", "search", "split", "dispose", "asyncDispose" };
  u32 r = ctor(&c, IP(I_SYMBOL)); DEFS(r, s); DEFS(IP(I_SYMBOL), p); constant(IP(I_SYMBOL), "@@toPrimitive", REF(nat(prim_, UNDEFV)), F_RO | F_HID);
  for (u32 i = 0; i < SY_COUNT; i++) constant(r, names[i], SYM(i), F_RO | F_HID | F_FIX);
  constant(IP(I_SYMBOL), "@@toStringTag", REF(word("Symbol")), F_RO | F_HID);
}

/* ---- Reflect. C knows whether a receiver or `new.target` was given. V8 looks at `new.target` first if there is no list. */
VIA(r_apply, r_apply, ARG(0), ARG(1), ARG(2), (u64)m)
VIA(r_construct, r_construct, ARG(0), ARG(1), n > 2 ? a[2] : n > 1 ? a[0] : UNDEFV, (u64)m)
VIA(r_get, r_get, ARG(0), ARG(1), n > 2 ? a[2] : ARG(0)) VIA(r_set, r_set, ARG(0), ARG(1), ARG(2), n > 3 ? a[3] : ARG(0))
VIA(r_define, r_define, ARG(0), ARG(1), ARG(2)) VIA(r_desc, r_desc, ARG(0), ARG(1))
VIA(r_has, r_has, ARG(0), ARG(1)) VIA(r_delete, r_delete, ARG(0), ARG(1)) VIA(r_setproto, r_setproto, ARG(0), ARG(1))
ONE(r_proto) ONE(r_extensible) ONE(r_keys) ONE(r_prevent)
void init_symbol(void);


#define ERROR_DOOR(name, which) VIA(name, error, which, UNDEFV, ARG(0), ARG(1))
ERROR_DOOR(c_error, I_ERROR) ERROR_DOOR(c_typeerror, I_TYPEERROR)
ERROR_DOOR(c_rangeerror, I_RANGEERROR) ERROR_DOOR(c_syntaxerror, I_SYNTAXERROR)
ERROR_DOOR(c_referenceerror, I_REFERENCEERROR) ERROR_DOOR(c_evalerror, I_EVALERROR)
ERROR_DOOR(c_urierror, I_URIERROR)
VIA(c_aggregateerror, error, I_AGGREGATEERROR, ARG(0), ARG(1), ARG(2))
SELF(e_string) ONE(e_capture) ONE(e_iserror)
void init_error(void) {
  static const struct { struct Def d; u8 proto; } k[] = { { { "Error", c_error, 1, D_CTOR }, I_ERROR }, { { "TypeError", c_typeerror, 1, D_CTOR }, I_TYPEERROR }, { { "RangeError", c_rangeerror, 1, D_CTOR }, I_RANGEERROR }, { { "SyntaxError", c_syntaxerror, 1, D_CTOR }, I_SYNTAXERROR },
    { { "ReferenceError", c_referenceerror, 1, D_CTOR }, I_REFERENCEERROR }, { { "EvalError", c_evalerror, 1, D_CTOR }, I_EVALERROR }, { { "URIError", c_urierror, 1, D_CTOR }, I_URIERROR }, { { "AggregateError", c_aggregateerror, 2, D_CTOR }, I_AGGREGATEERROR } };
  static const struct Def s[] = { { "captureStackTrace", e_capture, 2 }, { "isError", e_iserror, 1 } }, p[] = { { "toString", e_string, 0 } };
  u32 base = 0;
  for (u32 i = 0; i < sizeof k / sizeof *k; i++) {
    u32 r = ctor(&k[i].d, IP(k[i].proto)), o = IP(k[i].proto);
    constant(o, "name", REF(word(k[i].d.name)), F_HID); constant(o, "message", REF(EMPTY), F_HID);
    if (i) { u32 x = extras(rbody(r)); MAP(x)->proto = base | (MAP(x)->proto & 7); } else base = r;
  }
  MAP(extras(rbody(base)))->proto |= F_PROTO;
  DEFS(base, s); constant(base, "stackTraceLimit", bits(10), 0);
  DEFS(IP(I_ERROR), p);
  init_symbol();
  static const struct Def rf[] = { { "apply", r_apply, 3, D_FN, Q_RAPPLY }, { "construct", r_construct, 2 }, { "defineProperty", r_define, 3 }, { "deleteProperty", r_delete, 2 }, { "get", r_get, 2 }, { "getOwnPropertyDescriptor", r_desc, 2 }, { "getPrototypeOf", r_proto, 1 },
    { "has", r_has, 2 }, { "isExtensible", r_extensible, 1 }, { "ownKeys", r_keys, 1, D_FN, Q_ARG }, { "preventExtensions", r_prevent, 1 }, { "set", r_set, 3 }, { "setPrototypeOf", r_setproto, 2 } };
  DEFS(space("Reflect", true), rf);
}
