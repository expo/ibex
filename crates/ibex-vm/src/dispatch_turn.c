/* @ref LLP 0037.000#103 — a separate archive member supplies a disabled
 * descriptor when the executable has no signed region of its own. */
#include "dispatch_abi.h"
#include "dispatch_turn.h"
const struct IbexTurn ibex_aot_turn = { .id = UINT32_MAX };
