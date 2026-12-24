// @ref LLP 0037.000.001#compile-connected-regions — input tables and scratch for one offline proposal.
#include "planner.h"
#include <stdio.h>
#include <stdlib.h>

static_assert(sizeof(Op) == 29*4 && sizeof(Catch) == 2*4 && sizeof(Plan) == 21*4 &&
              sizeof(Site) == 7*4 && sizeof(Node) == 10*4 &&
              sizeof(Binding) == 5*4 && sizeof(Observation) == 4*4 && sizeof(Link) == 4*4 && sizeof(Votes) == 9*4, "unexpected planner layout");

// @ref LLP 0037.000.001#18-choose-producer-checks-together — separate cost certificate.
static int price(const uint32_t header[17]) {
    size_t n = header[1], m = header[2];
    if (n < 2 || n > 1048576 || m > 4194304) return 1;
    for (size_t i = 3; i < 9; ++i) if (header[i]) return 1;
    Offer *offers = calloc(m ? m : 1, sizeof(*offers));
    Search *nodes = calloc(n, sizeof(*nodes));
    Residual *arcs = calloc(2 + m * 2, sizeof(*arcs));
    uint32_t *queue = calloc(n, sizeof(*queue));
    uint64_t *flow = calloc(m ? m : 1, sizeof(*flow));
    int status = 1;
    if (offers && nodes && arcs && queue && flow &&
        fread(offers, sizeof(*offers), m, stdin) == m &&
        fgetc(stdin) == EOF && !ferror(stdin) &&
        budget(offers, m, nodes, n, arcs, 2 + m * 2, queue, n, flow, m) &&
        fwrite(header, sizeof(*header), 17, stdout) == 17 &&
        fwrite(flow, sizeof(*flow), m, stdout) == m && !fflush(stdout)) status = 0;
    free(flow);
    free(queue);
    free(arcs);
    free(nodes);
    free(offers);
    return status;
}

// @ref LLP 0037.000.001#5-recover-exactly-once — bounded guest depth, including recursion.
static int space(const uint32_t header[17]) {
    int reserve = header[0] != 0x01535849;
    int selective = header[0] == 0x03535849;
    static_assert(sizeof(Step) == 5*4 && sizeof(Room) == 4*4, "unexpected capacity layout");
    size_t n = header[1], levels = header[2];
    if (n < 2 || n > 1048576 || !levels || levels > 8) return 1;
    for (size_t i = 3; i < 9; ++i) if (header[i]) return 1;
    Step *steps = calloc(n, sizeof(*steps));
    Room *table = calloc(n * levels, sizeof(*table));
    Room *bytes = reserve ? calloc(n * levels, sizeof(*bytes)) : NULL;
    int status = 1;
    if (steps && table && (!reserve || bytes) &&
        fread(steps, sizeof(*steps), n, stdin) == n &&
        fgetc(stdin) == EOF && !ferror(stdin) &&
        capacity(steps, n, levels, reserve ? 1 : 0, selective, table, n * levels) &&
        (!reserve || capacity(steps, n, levels, 2, selective, bytes, n * levels)) &&
        fwrite(header, sizeof(*header), 17, stdout) == 17 &&
        fwrite(table, sizeof(*table), n * levels, stdout) == n * levels &&
        (!reserve || fwrite(bytes, sizeof(*bytes), n * levels, stdout) == n * levels) &&
        !fflush(stdout)) status = 0;
    free(bytes);
    free(table);
    free(steps);
    return status;
}

// @ref LLP 0037.000.001#27-keep-an-ordinary-continuation — one mask before each operation.
static int publish(const uint32_t header[17]) {
    static_assert(sizeof(Boundary) == 20*4 && sizeof(Publication) == 8*4, "unexpected slot layout");
    size_t n = header[1];
    if (n < 2 || n > 1048576) return 1;
    for (size_t i = 2; i < 9; ++i) if (header[i]) return 1;
    Boundary *rows = calloc(n, sizeof(*rows));
    Publication *out = calloc(n, sizeof(*out));
    int status = 1;
    if (rows && out && fread(rows, sizeof(*rows), n, stdin) == n &&
        fgetc(stdin) == EOF && !ferror(stdin) &&
        publications(rows, n, out, n) &&
        fwrite(header, sizeof(*header), 17, stdout) == 17 &&
        fwrite(out, sizeof(*out), n, stdout) == n && !fflush(stdout)) status = 0;
    free(out);
    free(rows);
    return status;
}

int main(void) {
    // Little-endian version, counts, input digest.
    uint32_t header[17];
    if (fread(header, sizeof(header), 1, stdin) != 1) return 1;
    if (header[0] == 0x01535849 || header[0] == 0x02535849 || header[0] == 0x03535849)
        return space(header);
    if (header[0] == 0x01465849) return price(header);
    if (header[0] == 0x01505849) return publish(header);
    int demand = header[0] == 0x08525849;
    if (!demand && header[0] != 0x07525849) return 1;
    size_t n = header[1], h = header[2], f = header[3];
    size_t a = header[4], v = header[5], l = header[6], p = header[7], d = header[8];
    if (!n || n > 1048576 || h > 1048576 || !f || f > n ||
        a > 16777216 || v <= f || v > 16777216 || l > 16777216 || p > 1048576 || d > 1048576) return 1;
    Op *ops = calloc(n, sizeof(*ops));
    Catch *edges = calloc(h ? h : 1, sizeof(*edges));
    Site *sites = calloc(n, sizeof(*sites));
    uint32_t *args = calloc(a ? a : 1, sizeof(*args));
    Observation *locals = calloc(d ? d : 1, sizeof(*locals));
    Votes *votes = calloc(p ? p : 1, sizeof(*votes));
    Plan *out = calloc(n, sizeof(*out));
    uint32_t *effects = calloc(f, sizeof(*effects));
    Fact *scratch = calloc(n, sizeof(*scratch));
    uint32_t *entries = calloc(f, sizeof(*entries));
    Node *nodes = calloc(n, sizeof(*nodes));
    Binding *slots = calloc(v, sizeof(*slots));
    Link *links = calloc(l ? l : 1, sizeof(*links));
    int status = 1;
    if (!ops || !edges || !sites || !args || !locals || !votes || !out || !effects || !scratch ||
        !entries || !nodes || !slots || !links) goto done;
    if (fread(ops, sizeof(*ops), n, stdin) != n ||
        fread(edges, sizeof(*edges), h, stdin) != h ||
        fread(sites, sizeof(*sites), n, stdin) != n ||
        fread(args, sizeof(*args), a, stdin) != a ||
        fread(locals, sizeof(*locals), d, stdin) != d ||
        fread(votes, sizeof(*votes), p, stdin) != p ||
        fgetc(stdin) != EOF || ferror(stdin)) goto done;
    if (!propose(ops, n, edges, h, out, n, effects, f, scratch, n) ||
        !graph(ops, n, edges, h, out, n, sites, n, args, a, votes, p,
               locals, d, demand, entries, f, nodes, n, slots, v, links, l)) goto done;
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
    free(votes);
    free(locals);
    free(args);
    free(sites);
    free(edges);
    free(ops);
    return status;
}
