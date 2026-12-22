/* @ref LLP 0004#byte-edit-distance-rows — shared linked descriptor. */
#ifndef IBEX_EDIT_DESCRIPTOR
#define IBEX_EDIT_DESCRIPTOR
struct AotEditRow {
    uint32_t fn_id, pc;
    uint8_t column, limit, minimum, matrix, previous, current, query, letter;
    uint8_t global_ic, method_ic, reserved[2];
};
_Static_assert(sizeof(struct AotEditRow) == 20, "AotEditRow ABI");
#endif
