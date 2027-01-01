/* The table for Proxy: what it does is in s/proxies.lsr. A function of C and its description are all that Laser S can't point to. */
#include "vm.h"
_Static_assert(offsetof(struct Proxy, what) == 4 && offsetof(struct Proxy, target) == 8 && offsetof(struct Proxy, handler) == 12 && offsetof(struct Proxy, props) == 16 && sizeof(struct Proxy) == 24 && offsetof(struct Nat, x) == 16, "s/proxies.lsr");

static JS(c_proxy) { return s_c_proxy(CAGE, ARG(0), ARG(1)); }
static JS(revocable) { return s_revocable(CAGE, ARG(0), ARG(1), (u64)m); }
static JS(revoke) { s_revoke(CAGE, W.fn); return UNDEFV; }
__attribute__((visibility("hidden"))) u32 ask_revoker(S_Cage *m, u64 proxy) { static const struct Def d = { "", revoke, 0 }; return nat(&d, proxy); }
void init_proxy(void) {
  static const struct Def c = { "Proxy", c_proxy, 2, D_CTOR }, s[] = { { "revocable", revocable, 2 } };
  DEFS(ctor(&c, 0), s);
}
