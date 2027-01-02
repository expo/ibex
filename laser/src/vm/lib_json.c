/* The old C signatures and DOOR calling convention supply CAGE to the S functions. */
#include "vm.h"
#include "doors.h"

DOOR(js_parse)
DOOR(js_stringify)
DOOR(js_raw)
DOOR(js_israw)
u64 json_parse(int line, u32 s, u32 lhdr, u32 dhdr) { return s_parse_text(CAGE, line, s, lhdr, dhdr); }

/* The VM still registers built-ins from C tables of function pointers. */
void init_json(void) {
  static const struct Def s[] = { { "parse", js_parse, 2 }, { "stringify", js_stringify, 3 },
                                  { "rawJSON", js_raw, 1 }, { "isRawJSON", js_israw, 1 } };
  DEFS(space("JSON", true), s);
}
