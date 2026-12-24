// @ref LLP 0037.000.001#use-laser-s-for-the-optimizer-and-recovery-planner — private offline worker.
// Build planner.h and planner.c from the same Laser S revision. Keep all tool
// checks enabled. A short read, a rejected table or a stop produces no plan.
#include "planner.h"
#include <stdio.h>
#include <stdlib.h>

static_assert(sizeof(Op) == 29 * 4 && sizeof(Catch) == 2 * 4 && sizeof(Plan) == 21 * 4,
              "unexpected planner layout");

int main(void) {
    // Little-endian version, row counts (including sentinels), input digest.
    uint32_t header[12];
    if (fread(header, sizeof(header), 1, stdin) != 1 || header[0] != 0x01525849) return 1;
    size_t n = header[1], h = header[2], f = header[3];
    if (!n || n > 1048576 || h > 1048576 || !f || f > n) return 1;
    Op *ops = calloc(n, sizeof(*ops));
    Catch *edges = calloc(h ? h : 1, sizeof(*edges));
    Plan *out = calloc(n, sizeof(*out));
    uint32_t *effects = calloc(f, sizeof(*effects));
    Fact *scratch = calloc(n, sizeof(*scratch));
    int status = 1;
    if (!ops || !edges || !out || !effects || !scratch) goto done;
    if (fread(ops, sizeof(*ops), n, stdin) != n ||
        fread(edges, sizeof(*edges), h, stdin) != h ||
        fgetc(stdin) != EOF || ferror(stdin)) goto done;
    if (!propose(ops, n, edges, h, out, n, effects, f, scratch, n)) goto done;
    if (fwrite(header, sizeof(header), 1, stdout) != 1 ||
        fwrite(effects, sizeof(*effects), f, stdout) != f ||
        fwrite(out, sizeof(*out), n, stdout) != n || fflush(stdout)) goto done;
    status = 0;
done:
    free(scratch);
    free(effects);
    free(out);
    free(edges);
    free(ops);
    return status;
}
