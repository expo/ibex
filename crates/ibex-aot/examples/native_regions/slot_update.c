// @ref LLP 0037.000.002#count-the-instructions-for-an-update — compare three arm64 updates.
// Standalone experiment with Clang on 32-bit two's-complement words.
// Each pointer addresses one exclusive, initialized slot. The caller has
// proved its class and the signed 29-bit range. An exit leaves it untouched.
typedef int Word;
_Static_assert(sizeof(Word) == 4 && (-1 >> 3) == -1, "arithmetic shift of int32");

enum { MIN_SMI = -268435456, MAX_SMI = 268435455 };
extern void slot_exit(Word *p, Word result);

void tagged_add_one(Word *p) {
    Word old = *p, next;
    if (__builtin_expect(__builtin_sadd_overflow(old, 8, &next), 0)) {
        slot_exit(p, (old >> 3) + 1);
        return;
    }
    *p = next;
}

void tagged_sub_one(Word *p) {
    Word old = *p, next;
    if (__builtin_expect(__builtin_ssub_overflow(old, 8, &next), 0)) {
        slot_exit(p, (old >> 3) - 1);
        return;
    }
    *p = next;
}

void unpack_add_one(Word *p) {
    Word result = (*p >> 3) + 1;
    if (__builtin_expect(result > MAX_SMI, 0)) {
        slot_exit(p, result);
        return;
    }
    *p = (Word)(((unsigned)result << 3) | 4u);
}

void raw_add_one(Word *p) {
    Word result = *p + 1;
    if (__builtin_expect(result > MAX_SMI, 0)) {
        slot_exit(p, result);
        return;
    }
    *p = result;
}

void raw_sub_one(Word *p) {
    Word result = *p - 1;
    if (__builtin_expect(result < MIN_SMI, 0)) {
        slot_exit(p, result);
        return;
    }
    *p = result;
}
