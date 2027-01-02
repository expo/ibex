/* What is written in Laser S, as C sees it. Its types and constants have S_ in front here: tools/s.sh. */
#pragma once
#include "s_ibex.h"
/* All memory of a running program: s/cage.lsrr. */
#define CAGE ((S_Cage *)0x8000000000ull)
#define MK (&CAGE->gc)
