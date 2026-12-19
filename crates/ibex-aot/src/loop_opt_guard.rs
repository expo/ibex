//! Bind the data and length of a dense array, or the value of a global, inside a speculative
//! block, or leave the block. Unlike `loop_opt::affine`, these passes accept ordinary arrays only.

use std::fmt::Write;

pub(crate) fn emit_array_guard(out: &mut String, r: u8, checked: bool) {
    emit_array_guard_for(out, r, checked, &format!("r{r}"));
}

pub(crate) fn emit_array_guard_for(out: &mut String, r: u8, checked: bool, value: &str) {
    let _ = writeln!(out, "        if (({value} & PTAG_MASK) != PTAG_OBJECT) break;");
    let _ = writeln!(
        out,
        "        uint8_t *_data{r}; uint32_t _len{r}, _kind{r}; {{"
    );
    let _ = writeln!(
        out,
        "            uint8_t *_a = cage + (uint32_t){value}; uint32_t _m, _s, _p, _dl;"
    );
    let max_kind = if checked { 2 } else { 0 };
    let _ = writeln!(
        out,
        "            memcpy(&_m, _a, 4); _kind{r} = _m >> 16; if ((_m & (0xffu | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || _kind{r} > {max_kind}u) break;"
    );
    let _ = writeln!(
        out,
        "            memcpy(&_len{r}, _a + 4, 4); memcpy(&_s, _a + 12, 4); memcpy(&_p, _a + 16, 4); if (_p || !_s) break;"
    );
    let _ = writeln!(
        out,
        "            memcpy(&_dl, cage + _s + 8, 4); if (_dl != _len{r}) break; _data{r} = cage + _s + 16; }}"
    );
}

pub(crate) fn global(out: &mut String, name: &str, ic: u8) {
    global_value(out, name, ic, "ics");
    let _ = writeln!(out, "        if ({name} >= FIRST_TAG_BITS) break;");
}

pub(crate) fn global_value(out: &mut String, name: &str, ic: u8, table: &str) {
    let _ = writeln!(
        out,
        "        uint64_t {name}; {{
            const uint8_t *g = cage + vm->global_obj; uint64_t h; memcpy(&h,g,8);
            const PicEntry *e = {table}[{ic}].entries;
            if (!e->shape_id || e->shape_id != (uint32_t)(h >> 32)) break;
            uint32_t cap = (uint16_t)(h >> 16), slot = e->slot;
            if ((e->kind_epoch & 255u) == PIC_OWN_OVERFLOW) slot += cap;
            else if ((e->kind_epoch & 255u) != PIC_OWN_INLINE || slot >= cap) break;
            if (!inline_read_own_slot(cage,g,cap,slot,&{name})) break;
        }}"
    );
}
