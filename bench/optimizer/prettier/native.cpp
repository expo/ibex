// @ref LLP 0037.000#19 — replay the same ordered classifier inputs as JavaScript.
// @ref LLP 0037.006#7 — one representative per category, tag and ordered key list.
#include <array>
#include <cstdint>
#include <iostream>
#include <string_view>
#include <unordered_set>
#include <vector>

namespace {
using Text = std::string_view;
using Types = std::unordered_set<Text>;

// The native reference knows the input variant and the type field's location.
// Other properties are unobserved. The result still depends on string membership.
enum class Kind { String, Array, Record };
struct Document {
    Kind kind;
    Text type;
};

#include "trace.inc"

Text classify(const Document& doc, const Types& types) {
    if (doc.kind == Kind::String) return "string";
    if (doc.kind == Kind::Array) return "array";
    if (types.find(doc.type) != types.end()) return doc.type;
    return {};
}
} // namespace

int main() {
    const Types types(valid_types.begin(), valid_types.end());
    for (std::size_t i = 0; i < palette.size(); ++i) {
        if (classify(palette[i], types) != expected[i]) return 1;
    }
    if (!classify({Kind::Record, "unknown"}, types).empty()) return 1;

    std::vector<const Document*> docs;
    docs.reserve(visit_count);
    for (Text chunk : sequence) {
        for (char index : chunk) docs.push_back(&palette.at(index - 'A'));
    }
    if (docs.size() != visit_count) return 1;

    std::uint64_t sum = 0, weighted = 0;
    for (unsigned pass = 0; pass < PASSES; ++pass) {
        for (std::size_t i = 0; i < docs.size(); ++i) {
            const auto length = classify(*docs[i], types).size();
            sum += length;
            weighted += (i + 1) * length;
        }
    }
    if (sum != PASSES * expected_sum || weighted != PASSES * expected_weighted) return 1;
    std::cout << sum / PASSES << ' ' << weighted / PASSES << '\n';
}
