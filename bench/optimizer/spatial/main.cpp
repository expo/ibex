// @ref LLP 0037.000#19 — compile separately without LTO so every pass repeats the search.
#include <cstdio>

int find(double x, double y);
#ifdef SPATIAL_TRACE
extern long long visits, calls;
#endif

int main() {
    long long sum = 0, weighted = 0;
    for (int pass = 0; pass < NTRIPS; ++pass) {
        for (int i = 0; i < 600; ++i) {
            const int answer = find(i * 73 % 1000 + 0.5, i * 137 % 1000 + 0.5);
            sum += answer;
            weighted += (i + 1) * answer;
#ifdef SPATIAL_TRACE
            std::printf("%d %lld %lld\n", answer, calls, visits);
#endif
        }
    }
    std::printf("%lld %lld\n", sum, weighted);
}
