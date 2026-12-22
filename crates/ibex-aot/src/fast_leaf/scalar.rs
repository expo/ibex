use super::*;

/// Shared by the leaf emitters. Only reads and scalar operations
/// belong here. A miss must leave the entire caller safe to replay.
pub(crate) fn emit_scalar(out: &mut String, view: &ModuleView<'_>, op: DecodedOp) -> bool {
    emit(out, view, op, "unpack_sv")
}

pub(super) fn emit(out: &mut String, view: &ModuleView<'_>, op: DecodedOp, unpack: &str) -> bool {
    match op {
        DecodedOp::Mov { dst, src } => {
            let _ = writeln!(out, "    r{dst} = r{src};");
        }
        DecodedOp::LoadUndef(dst) => {
            let _ = writeln!(out, "    r{dst} = ETAG_UNDEFINED;");
        }
        DecodedOp::LoadNull(dst) => {
            let _ = writeln!(out, "    r{dst} = ETAG_NULL;");
        }
        DecodedOp::LoadTrue(dst) => {
            let _ = writeln!(out, "    r{dst} = ETAG_TRUE;");
        }
        DecodedOp::LoadFalse(dst) => {
            let _ = writeln!(out, "    r{dst} = ETAG_FALSE;");
        }
        DecodedOp::LoadZero(dst) => {
            let _ = writeln!(out, "    r{dst} = UINT64_C(0);");
        }
        DecodedOp::LoadI8 { dst, imm } => {
            let bits = (imm as f64).to_bits();
            let _ = writeln!(out, "    r{dst} = UINT64_C(0x{bits:016x});");
        }
        DecodedOp::LoadI32 { dst, imm } => {
            let bits = (imm as f64).to_bits();
            let _ = writeln!(out, "    r{dst} = UINT64_C(0x{bits:016x});");
        }
        DecodedOp::LoadConstF64 { dst, idx } => {
            let bits = canonical_f64_bits(view.const_f64(idx).unwrap_or(f64::NAN));
            let _ = writeln!(out, "    r{dst} = UINT64_C(0x{bits:016x});");
        }
        DecodedOp::LoadStr { dst, sid } => {
            let _ = writeln!(
                out,
                "    {{ uint32_t _sp = vm->mod_strings[{sid}u]; if (__builtin_expect(_sp == 0u, 0)) FL_BAIL(); r{dst} = PTAG_STRING | (uint64_t)_sp; }}"
            );
        }
        DecodedOp::LoadGlobal(dst) => {
            let _ = writeln!(out, "    r{dst} = PTAG_OBJECT | (uint64_t)vm->global_obj;");
        }
        DecodedOp::LoadThis(dst) => {
            let _ = writeln!(out, "    r{dst} = this_v;");
        }
        DecodedOp::GetUpval { dst, idx } => {
            let _ = writeln!(
                out,
                "    {{ uint32_t _sv; memcpy(&_sv, cage + cl_off + 24u + (size_t){idx}u * 4u, 4); r{dst} = {unpack}(cage, _sv); }}"
            );
        }
        DecodedOp::GetUpvals { dst, start, count } => {
            for i in 0..(count as usize) {
                let _ = writeln!(
                    out,
                    "    {{ uint32_t _sv; memcpy(&_sv, cage + cl_off + 24u + (size_t){}u * 4u, 4); r{} = {unpack}(cage, _sv); }}",
                    start as usize + i,
                    dst as usize + i
                );
            }
        }
        DecodedOp::LoadCell { dst, cell } => {
            // Pass-4 verifier + IBS0 snapshot validation guarantee `r{cell}` is a live `CELL_UPVAL_CELL`.
            let _ = writeln!(
                out,
                "    {{ uint32_t _sv; memcpy(&_sv, cage + (uint32_t)r{cell} + OFF_UPVAL_VALUE, 4); r{dst} = {unpack}(cage, _sv); }}"
            );
        }

        DecodedOp::Add { dst, a, b } | DecodedOp::AddN { dst, a, b } => {
            emit_fl_bin_arith(out, dst, a, b, "+");
        }
        DecodedOp::Sub { dst, a, b } | DecodedOp::SubN { dst, a, b } => {
            emit_fl_bin_arith(out, dst, a, b, "-");
        }
        DecodedOp::Mul { dst, a, b } | DecodedOp::MulN { dst, a, b } => {
            emit_fl_bin_arith(out, dst, a, b, "*");
        }
        DecodedOp::Div { dst, a, b } | DecodedOp::DivN { dst, a, b } => {
            emit_fl_bin_arith(out, dst, a, b, "/");
        }
        DecodedOp::Mod { dst, a, b } => {
            let _ = writeln!(
                out,
                "    if (__builtin_expect(!((r{a} < FIRST_TAG_BITS) & (r{b} < FIRST_TAG_BITS)), 0)) FL_BAIL();"
            );
            let _ = writeln!(
                out,
                "    r{dst} = f64_to_u64(fmod(u64_to_f64(r{a}), u64_to_f64(r{b})));"
            );
        }
        DecodedOp::Neg { dst, src } => {
            let _ = writeln!(
                out,
                "    if (__builtin_expect(!(r{src} < FIRST_TAG_BITS), 0)) FL_BAIL();"
            );
            let _ = writeln!(out, "    r{dst} = f64_to_u64(-u64_to_f64(r{src}));");
        }
        DecodedOp::IncDec { dst, old, delta } => {
            let _ = writeln!(out, "    if (__builtin_expect(r{old} >= FIRST_TAG_BITS, 0)) FL_BAIL();");
            if delta == 0 {
                if dst != old {
                    let _ = writeln!(out, "    r{dst} = r{old};");
                }
            } else {
                let _ = writeln!(out, "    r{dst} = f64_to_u64(u64_to_f64(r{old}) + (double)({delta}));");
            }
        }
        DecodedOp::AddI8N { dst, src, imm } => {
            let _ = writeln!(
                out,
                "    if (__builtin_expect(!(r{src} < FIRST_TAG_BITS), 0)) FL_BAIL();"
            );
            let _ = writeln!(
                out,
                "    r{dst} = f64_to_u64(u64_to_f64(r{src}) + (double)({imm}));"
            );
        }
        DecodedOp::BitAndI8N { dst, src, imm } => {
            let _ = writeln!(out, "    if (__builtin_expect(!(r{src} < FIRST_TAG_BITS), 0)) FL_BAIL();");
            let _ = writeln!(out, "    {{ double _da = u64_to_f64(r{src}); r{dst} = f64_to_u64((double)(js_to_i32(_da) & (int32_t)({imm}))); }}");
        }
        DecodedOp::BitAndU16N { dst, src, imm } => {
            let _ = writeln!(out, "    if (__builtin_expect(!(r{src} < FIRST_TAG_BITS), 0)) FL_BAIL();");
            let _ = writeln!(out, "    {{ double _da = u64_to_f64(r{src}); r{dst} = f64_to_u64((double)(js_to_i32(_da) & (int32_t)({imm}u))); }}");
        }
        DecodedOp::ShlI8 { dst, src, imm } => {
            let _ = writeln!(out, "    if (__builtin_expect(!(r{src} < FIRST_TAG_BITS), 0)) FL_BAIL();");
            let _ = writeln!(out, "    {{ double _da = u64_to_f64(r{src}); r{dst} = f64_to_u64((double)(int32_t)((uint32_t)js_to_i32(_da) << {}u)); }}", imm & 31);
        }
        DecodedOp::ShrI8 { dst, src, imm } => {
            let _ = writeln!(out, "    if (__builtin_expect(!(r{src} < FIRST_TAG_BITS), 0)) FL_BAIL();");
            let _ = writeln!(out, "    {{ double _da = u64_to_f64(r{src}); r{dst} = f64_to_u64((double)(js_to_i32(_da) >> {}u)); }}", imm & 31);
        }
        DecodedOp::UShrI8 { dst, src, imm } => {
            let _ = writeln!(out, "    if (__builtin_expect(!(r{src} < FIRST_TAG_BITS), 0)) FL_BAIL();");
            let _ = writeln!(out, "    {{ double _da = u64_to_f64(r{src}); r{dst} = f64_to_u64((double)(((uint32_t)js_to_i32(_da)) >> {}u)); }}", imm & 31);
        }
        DecodedOp::BitAnd { dst, a, b } => {
            emit_fl_bit_binop(out, dst, a, b, "(double)(js_to_i32(_da) & js_to_i32(_db))");
        }
        DecodedOp::BitOr { dst, a, b } => {
            emit_fl_bit_binop(out, dst, a, b, "(double)(js_to_i32(_da) | js_to_i32(_db))");
        }
        DecodedOp::BitXor { dst, a, b } => {
            emit_fl_bit_binop(out, dst, a, b, "(double)(js_to_i32(_da) ^ js_to_i32(_db))");
        }
        DecodedOp::Shl { dst, a, b } => {
            emit_fl_bit_binop(
                out,
                dst,
                a,
                b,
                "(double)(int32_t)((uint32_t)js_to_i32(_da) << ((uint32_t)js_to_i32(_db) & 31u))",
            );
        }
        DecodedOp::Shr { dst, a, b } => {
            emit_fl_bit_binop(
                out,
                dst,
                a,
                b,
                "(double)(js_to_i32(_da) >> ((uint32_t)js_to_i32(_db) & 31u))",
            );
        }
        DecodedOp::UShr { dst, a, b } => {
            emit_fl_bit_binop(
                out,
                dst,
                a,
                b,
                "(double)(((uint32_t)js_to_i32(_da)) >> ((uint32_t)js_to_i32(_db) & 31u))",
            );
        }
        DecodedOp::BitNot { dst, src } => {
            let _ = writeln!(
                out,
                "    if (__builtin_expect(!(r{src} < FIRST_TAG_BITS), 0)) FL_BAIL();"
            );
            let _ = writeln!(
                out,
                "    r{dst} = f64_to_u64((double)(~js_to_i32(u64_to_f64(r{src}))));"
            );
        }
        DecodedOp::Not { dst, src } => {
            out.push_str("    {\n");
            emit_fast_truthy(out, src, "_nt");
            let _ = writeln!(out, "    r{dst} = _nt ? ETAG_FALSE : ETAG_TRUE; }}");
        }
        DecodedOp::TypeOf { dst, src } => {
            let _ = writeln!(out, "    r{dst} = inline_typeof_val(vm, cage, r{src});");
        }

        DecodedOp::Eq { dst, a, b } => emit_fl_num_cmp(out, dst, a, b, "=="),
        DecodedOp::Neq { dst, a, b } => emit_fl_num_cmp(out, dst, a, b, "!="),
        DecodedOp::Lt { dst, a, b } => emit_fl_num_cmp(out, dst, a, b, "<"),
        DecodedOp::Le { dst, a, b } => emit_fl_num_cmp(out, dst, a, b, "<="),
        DecodedOp::Gt { dst, a, b } => emit_fl_num_cmp(out, dst, a, b, ">"),
        DecodedOp::Ge { dst, a, b } => emit_fl_num_cmp(out, dst, a, b, ">="),
        DecodedOp::StrictEq { dst, a, b } => emit_fl_strict_eq(out, dst, a, b, false),
        DecodedOp::StrictNeq { dst, a, b } => emit_fl_strict_eq(out, dst, a, b, true),

        DecodedOp::GetLength { dst, obj } => {
            let _ = writeln!(out, "    if ((r{obj} & PTAG_MASK) == PTAG_OBJECT) {{");
            let _ = writeln!(out, "        const uint8_t *_o = cage + (uint32_t)r{obj}; uint32_t _m; memcpy(&_m, _o, 4); uint32_t _k = _m & 0xffu;");
            let _ = writeln!(out, "        if (__builtin_expect(_k == CELL_ARRAY, 1)) {{ uint32_t _l; memcpy(&_l, _o + 4, 4); r{dst} = f64_to_u64((double)_l); }}");
            let _ = writeln!(out, "        else if (_k == CELL_TYPED_ARRAY && (_m & FLAG_TA_AUTO_LEN) == 0u) {{ uint32_t _ab, _tp, _ta_h; memcpy(&_ab, _o + 8, 4); memcpy(&_tp, _o + 32, 4); memcpy(&_ta_h, _o + 24, 4); if (_ab == 0u || _tp != 0u) FL_BAIL(); uint32_t _am, _aept; memcpy(&_am, cage + _ab, 4); memcpy(&_aept, cage + _ab + 16, 4); const uint8_t *_ep; uint32_t _el; if ((_am & 0xffu) != CELL_ARRAY_BUFFER || (_am & FLAG_AB_RESIZABLE) != 0u || _aept != _ta_h || !ept_resolve_buffer_ro(vm, _aept, &_ep, &_el)) FL_BAIL(); uint32_t _l; memcpy(&_l, _o + 4, 4); r{dst} = f64_to_u64((double)_l); }} else FL_BAIL();");
            let _ = writeln!(out, "    }} else if ((r{obj} & PTAG_MASK) == PTAG_STRING) {{");
            let _ = writeln!(out, "        uint32_t _l; memcpy(&_l, cage + (uint32_t)r{obj} + 4, 4); r{dst} = f64_to_u64((double)_l);");
            let _ = writeln!(out, "    }} else FL_BAIL();");
        }

        DecodedOp::GetGlobalById { dst, atom, ic } => {
            let _ = writeln!(out, "    {{ const uint8_t *_g = cage + vm->global_obj; uint64_t _h; memcpy(&_h, _g, 8);");
            let _ = writeln!(out, "      const PicEntry *_e = ics[{ic}u].entries; uint32_t _cap = (uint32_t)_h >> 16, _gsh = (uint32_t)(_h >> 32), _k, _slot, _aux;");
            let _ = writeln!(out, "      if (__builtin_expect(_e[0].shape_id && _e[0].shape_id == _gsh, 1)) {{ _k = _e[0].kind_epoch & 0xffu; _slot = _e[0].slot; _aux = _e[0].aux_u32; }}");
            let _ = writeln!(out, "      else if (__builtin_expect(_e[3].shape_id != 0u, 0)) {{ uint32_t _mk = (vm->cur_module_id << 16) | (uint32_t){atom}u;");
            let _ = writeln!(out, "          const MegaGetEntry *_me = &vm->mega_get[((_gsh * 2654435761u) ^ (_mk * 40503u)) & 4094u];");
            let _ = writeln!(out, "          if (_me->shape_id != _gsh || _me->mod_key != _mk) _me++;");
            let _ = writeln!(out, "          if (__builtin_expect(_me->shape_id != _gsh || _me->mod_key != _mk, 0)) FL_BAIL();");
            let _ = writeln!(out, "          _k = _me->kind_epoch & 0xffu; _slot = _me->slot; _aux = _me->aux_u32; }} else FL_BAIL();");
            let _ = writeln!(out, "      if (_k == PIC_OWN_OVERFLOW && _aux == _cap && _slot <= UINT32_MAX - _cap) _slot += _cap;");
            let _ = writeln!(out, "      else if (_k != PIC_OWN_INLINE || _slot >= _cap) FL_BAIL();");
            let _ = writeln!(out, "      if (!inline_read_own_slot(cage, _g, _cap, _slot, &r{dst})) FL_BAIL(); }}");
        }

        _ => return false,
    }
    true
}
