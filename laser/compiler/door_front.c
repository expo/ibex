// The parser for driver.c. It is a program of its own: its names are not those of the later stages, so nothing else of it may be seen.
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include "stage.h"
bool front_of(const uint8_t *source, size_t n, const uint8_t *name, size_t m, uint32_t flags, uint8_t **to, size_t *many) {
  list_u8 got = {0}, why = {0}; bool ok = true; if (flags == UINT32_MAX) names(source, n, name, m, &got); else ok = stage(source, n, name, m, flags, 1, &got, &why);
  const list_u8 *l = ok ? &got : &why; *many = length(l); if (!(*to = malloc(*many + 1))) abort(); copy_out(l, *to, *many); end_list_u8(&got); end_list_u8(&why); return ok;
}
