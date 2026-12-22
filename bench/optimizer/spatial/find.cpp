// @ref LLP 0037.000#19 — compare a nearest-point walk over the same frozen triangulation.
#include "arrays.h"
#include <iterator>

#ifdef SPATIAL_TRACE
long long visits = 0, calls = 0;
#endif

static double distanceSquared(int i, double x, double y) {
    const double dx = x - points[2 * i];
    const double dy = y - points[2 * i + 1];
    return dx * dx + dy * dy;
}

static int step(int i, double x, double y) {
#ifdef SPATIAL_TRACE
    ++calls;
#endif
    constexpr int count = std::size(points) / 2;
    const int first = inedges[i];
    if (first == -1) return (i + 1) % count;

    int best = i;
    double nearest = distanceSquared(i, x, y);
    int edge = first;
    do {
#ifdef SPATIAL_TRACE
        ++visits;
#endif
        const int neighbor = triangles[edge];
        const double distance = distanceSquared(neighbor, x, y);
        if (distance < nearest) {
            nearest = distance;
            best = neighbor;
        }
        edge = edge % 3 == 2 ? edge - 2 : edge + 1;
        if (int(triangles[edge]) != i) break;
        edge = halfedges[edge];
        if (edge == -1) {
            const int next = hull[(hullIndex[i] + 1) % std::size(hull)];
            if (next != neighbor && distanceSquared(next, x, y) < nearest) return next;
            break;
        }
    } while (edge != first);
    return best;
}

int find(double x, double y) {
    if (x != x || y != y) return -1;
    int i = 0;
    for (;;) {
        const int next = step(i, x, y);
        if (next < 0 || next == i || next == 0) return next;
        i = next;
    }
}
