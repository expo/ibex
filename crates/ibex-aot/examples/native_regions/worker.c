// @ref LLP 0037.000.001#compile-connected-regions — input tables and scratch for one offline proposal.
#include "planner.h"
#include <stdio.h>
#include <stdlib.h>

static_assert(sizeof(Op) == 29*4 && sizeof(Catch) == 2*4 && sizeof(Plan) == 21*4 &&
              sizeof(Site) == 7*4 && sizeof(Node) == 10*4 &&
              sizeof(Binding) == 3*4 && sizeof(Link) == 2*4, "unexpected planner layout");

int main(void) {
    // Little-endian version, counts, reserved word, input digest.
    uint32_t header[16];
    if (fread(header, sizeof(header), 1, stdin) != 1 || header[0] != 0x02525849 || header[7]) return 1;
    size_t n = header[1], h = header[2], f = header[3];
    size_t a = header[4], v = header[5], l = header[6];
    if (!n || n > 1048576 || h > 1048576 || !f || f > n ||
        a > 16777216 || v <= f || v > 16777216 || l > 16777216) return 1;
    Op *ops = calloc(n, sizeof(*ops));
    Catch *edges = calloc(h ? h : 1, sizeof(*edges));
    Site *sites = calloc(n, sizeof(*sites));
    uint32_t *args = calloc(a ? a : 1, sizeof(*args));
    Plan *out = calloc(n, sizeof(*out));
    uint32_t *effects = calloc(f, sizeof(*effects));
    Fact *scratch = calloc(n, sizeof(*scratch));
    uint32_t *entries = calloc(f, sizeof(*entries));
    Node *nodes = calloc(n, sizeof(*nodes));
    Binding *slots = calloc(v, sizeof(*slots));
    Link *links = calloc(l ? l : 1, sizeof(*links));
    int status = 1;
    if (!ops || !edges || !sites || !args || !out || !effects || !scratch ||
        !entries || !nodes || !slots || !links) goto done;
    if (fread(ops, sizeof(*ops), n, stdin) != n ||
        fread(edges, sizeof(*edges), h, stdin) != h ||
        fread(sites, sizeof(*sites), n, stdin) != n ||
        fread(args, sizeof(*args), a, stdin) != a ||
        fgetc(stdin) != EOF || ferror(stdin)) goto done;
    if (!propose(ops, n, edges, h, out, n, effects, f, scratch, n) ||
        !graph(ops, n, edges, h, out, n, sites, n, args, a, entries, f, nodes, n, slots, v, links, l)) goto done;
    if (fwrite(header, sizeof(header), 1, stdout) != 1 ||
        fwrite(effects, sizeof(*effects), f, stdout) != f ||
        fwrite(out, sizeof(*out), n, stdout) != n ||
        fwrite(nodes, sizeof(*nodes), n, stdout) != n ||
        fwrite(slots, sizeof(*slots), v, stdout) != v ||
        fwrite(links, sizeof(*links), l, stdout) != l || fflush(stdout)) goto done;
    status = 0;
done:
    free(links);
    free(slots);
    free(nodes);
    free(entries);
    free(scratch);
    free(effects);
    free(out);
    free(args);
    free(sites);
    free(edges);
    free(ops);
    return status;
}
