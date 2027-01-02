/* What s/values.lsr and s/errors.lsr can't say themselves. What C calls of them is in vm.h: one line each that leads to Laser S. */
#include "vm.h"
#define D __attribute__((visibility("hidden")))
_Static_assert(A_SUB == S_A_SUB && A_POW == S_A_POW && A_SHR == S_A_SHR && A_USHR == A_SHR + 1 && Q_USHR - Q_SUB == A_USHR - A_SUB && Q_GE - Q_LT == 3, "`s_q_bin` in asks.lsr counts the operators the same way");

/* ---- what the programs' bitcode asks for by these names */
f64 str_num(u32 s) { return s_text_number(CAGE, s); }
void too_deep(int line) { s_too_deep(CAGE, line); }
/* The table lies outside of the cage, and programs look into it before they ask. What a proxy stands for can be a function or none, so its kind says nothing. */
u32 *TYPEOF;
u64 type_of(u64 v) { u32 t = s_type_of(CAGE, v); if (is_ref(v) && WHAT(raw_of(v)) != K_PROXY) TYPEOF[HDR((u32)v)] = t; return REF(t); }

/* ---- the address of the frame, which no other language has */
bool deep(void) { if (LIKELY((char *)__builtin_frame_address(0) >= X.stack && X.vsp < VS_END)) return false; too_deep(line_now()); return true; }

/* ---- the lines of the program lie where the system has put its file */
int line_at(u32 pc) { return s_line_at(P.lines, P.nlines, pc); }
int line_now(void) { return line_at(s_place_now(CAGE)); }
D i32 ask_line(const S_Cage *m) { return line_now(); }

/* ---- `X.what` is an address of C, and much of what it leads to stands in C */
D u64 ask_lasting(const u8 *p, u32 n) { static char b[600]; if (n > sizeof b - 1) n = sizeof b - 1; memcpy(b, p, n); b[n] = 0; return (u64)b; }
D u32 ask_said(u64 what, u8 *to, u32 room) { u32 n = (u32)strnlen((const char *)what, room); memcpy(to, (const char *)what, n); return n; }

/* ---- the rooms for texts that grow are a table of C that programs have the address of */
D u32 ask_grow(S_Cage *m, u32 s, u32 t, bool own) { return str_grow(s, t, own); }
