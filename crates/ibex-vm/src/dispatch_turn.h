/* @ref LLP 0037.000#103 — emitted by the offline compiler, never guest data. */
struct IbexTurn {
    uint32_t id, pc;
    IbexAotFn entry;
    /* @ref LLP 0037.000#107 — the disabled owner ID reserves the observation
     * form. Its argument is the header offset and it cannot return fuel. */
    union {
        /* @ref LLP 0037.000#113 — concrete owner, null entry. Returns a
         * forward byte distance after one guest call or zero on a miss. */
        uint32_t (*step)(VmState *, CallFrame *);
        void (*observe)(VmState *, CallFrame *, uint32_t);
        uint32_t (*run)(VmState *, CallFrame *, uint32_t);
    };
};
extern int32_t ibex_turn_matches(const VmState *, const uint8_t *, size_t, uint32_t);
