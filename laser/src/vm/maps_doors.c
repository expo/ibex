/* Map, Set and the weak ones: s/maps.lsr does the work. Here is what C sees of it. */
#include "vm.h"
#include "doors.h"

/* The functions that programs see get their arguments in registers. NatFn is a type of C, and so is the table of them. */
#define GO0(name, call, ...) static JS(name) { return s_##call(CAGE, __VA_ARGS__); }
#define SELF0(name) GO0(name, name, self)
#define SELF1(name) GO0(name, name, self, ARG(0))
#define SELF2(name) GO0(name, name, self, ARG(0), ARG(1))
/* for both, a Map and a Set */
#define BOTH(name, call, ...) GO0(m_##name, call, self, false, ##__VA_ARGS__) GO0(s_##name, call, self, true, ##__VA_ARGS__)
GO0(c_map, new_table, G_MAP, ARG(0), (u64)m) GO0(c_set, new_table, G_SET, ARG(0), (u64)m) GO0(c_wmap, new_table, G_WMAP, ARG(0), (u64)m) GO0(c_wset, new_table, G_WSET, ARG(0), (u64)m)
SELF1(m_get) SELF1(m_has) SELF2(m_set) SELF1(m_delete) SELF1(s_has) SELF1(s_add) SELF1(s_delete)
BOTH(clear, table_clear) BOTH(size, table_size) BOTH(keys, walk, 0, (u64)m) BOTH(values, walk, 1, (u64)m) BOTH(entries, walk, 2, (u64)m) BOTH(each, for_all, ARG(0), ARG(1))
GO0(map_group, group, ARG(0), ARG(1), (u64)m)
#define WITH(name, what) GO0(s_##name, set_with, self, ARG(0), what)
WITH(union, 0) WITH(inter, 1) WITH(diff, 2) WITH(sym, 3) WITH(sub, 4) WITH(super, 5) WITH(disj, 6)
SELF1(w_get) SELF2(w_set) SELF1(v_add) GO0(w_has, weak_has, self, false, ARG(0)) GO0(v_has, weak_has, self, true, ARG(0)) GO0(w_delete, weak_delete, self, false, ARG(0)) GO0(v_delete, weak_delete, self, true, ARG(0))
GO0(c_wref, new_weak_ref, ARG(0)) SELF0(wr_deref) GO0(c_final, new_registry, ARG(0)) GO0(fr_register, fr_register, self, ARG(0), ARG(1), ARG(2)) SELF1(fr_unregister)
static JS(species_) { return self; }
u64 each_in(u64 o, u64 f, u64 t, u64 it) { return s_each_in(CAGE, o, f, t, it); }

/* Whether `size` of maps or sets is still the one from above. Only C can say which function of C a getter leads to, and only it has a place to keep the answer. */
bool size_usual(bool set) {
  static u32 ok[2]; if (LIKELY(ok[set] == W.epoch + 1)) return true;
  u32 b = IP(set ? I_SET : I_MAP); struct Prop p;
  if (!own(rbody(b), TV(size), &p) || !(p.flags & F_ACC) || !p.get || HDR(rbody(p.get)) != G_NATIVE || NAT(rbody(p.get))->def->fn != (set ? s_size : m_size)) return false;
  as_proto(b); ok[set] = W.epoch + 1; return true;
}

/* All of one kind, in the order that Node has. */
#define NEW_ONE(id, name, fn, len, ...) { static const struct Def c = { name, fn, len, D_CTOR }, d[] = { __VA_ARGS__ }; r = ctor(&c, IP(id)); DEFS(IP(id), d); }
#define TAG(id, tag) constant(IP(id), "@@toStringTag", REF(word(tag)), F_RO | F_HID);
#define KNOW(at, proto, name) W.i[at] = (u32)get(REF(IP(proto)), REF(word(name)));
#define ALSO(id, name, at) constant(IP(id), name, REF(IP(at)), F_HID);
void init_map(void) {
  static const struct Def sp[] = { { "@@species", species_, 0, D_GET } }, mg[] = { { "groupBy", map_group, 2 } }; u32 r;
  NEW_ONE(I_MAP, "Map", c_map, 0, { "get", m_get, 1, D_FN, Q_ANY, NF_MGET }, { "set", m_set, 2, D_FN, Q_ANY, NF_MSET }, { "has", m_has, 1, D_FN, Q_ANY, NF_MHAS }, { "delete", m_delete, 1 }, { "clear", m_clear, 0 },
    { "entries", m_entries, 0 }, { "forEach", m_each, 1 }, { "keys", m_keys, 0 }, { "size", m_size, 0, D_GET }, { "values", m_values, 0 })
  DEFS(r, mg); DEFS(r, sp); KNOW(I_FMAPENTRIES, I_MAP, "entries") KNOW(I_FMGET, I_MAP, "get") KNOW(I_FMSET, I_MAP, "set") KNOW(I_FMHAS, I_MAP, "has") TAG(I_MAP, "Map") ALSO(I_MAP, "@@iterator", I_FMAPENTRIES)
  NEW_ONE(I_SET, "Set", c_set, 0, { "has", s_has, 1, D_FN, Q_ANY, NF_SHAS }, { "add", s_add, 1, D_FN, Q_ANY }, { "delete", s_delete, 1 }, { "difference", s_diff, 1 }, { "clear", s_clear, 0 }, { "entries", s_entries, 0 }, { "forEach", s_each, 1 },
    { "intersection", s_inter, 1 }, { "isSubsetOf", s_sub, 1 }, { "isSupersetOf", s_super, 1 }, { "isDisjointFrom", s_disj, 1 }, { "size", s_size, 0, D_GET }, { "symmetricDifference", s_sym, 1 }, { "union", s_union, 1 }, { "values", s_values, 0 })
  DEFS(r, sp); KNOW(I_FSETVALUES, I_SET, "values") KNOW(I_FSHAS, I_SET, "has") KNOW(I_FSADD, I_SET, "add") ALSO(I_SET, "keys", I_FSETVALUES) TAG(I_SET, "Set") ALSO(I_SET, "@@iterator", I_FSETVALUES)
  NEW_ONE(I_WEAKMAP, "WeakMap", c_wmap, 0, { "delete", w_delete, 1 }, { "get", w_get, 1, D_FN, Q_ANY }, { "set", w_set, 2 }, { "has", w_has, 1, D_FN, Q_ANY }) KNOW(I_FWGET, I_WEAKMAP, "get") KNOW(I_FWHAS, I_WEAKMAP, "has") TAG(I_WEAKMAP, "WeakMap")
  NEW_ONE(I_WEAKSET, "WeakSet", c_wset, 0, { "delete", v_delete, 1 }, { "has", v_has, 1, D_FN, Q_ANY }, { "add", v_add, 1 }) TAG(I_WEAKSET, "WeakSet")
  NEW_ONE(I_WEAKREF, "WeakRef", c_wref, 1, { "deref", wr_deref, 0 }) TAG(I_WEAKREF, "WeakRef")
  NEW_ONE(I_FINALIZATION, "FinalizationRegistry", c_final, 1, { "register", fr_register, 2 }, { "unregister", fr_unregister, 1 }) TAG(I_FINALIZATION, "FinalizationRegistry")
}
