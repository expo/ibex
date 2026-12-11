//! Opt-in synchronous SQLite host operations (`node:sqlite` `DatabaseSync`, `LLP 0019`, `LLP 0031` Slice 1B).
//!
//! Compiled ONLY when the `sqlite` Cargo feature is enabled (`0 bytes` in `ibex-stub-cli`,
//! `ibex-stub-crypto`, `ibex-stub-net`, `ibex-vm`, and `ibex-cli`).
//!
//! @ref LLP 0031#slice-1b--streaming-nodesqlite-row-materialization--cached-column-metadata-b3 — streaming pre-shaped SQLite rows

use super::{alloc_str_val, alloc_u8_array, set_prop, throw_io, try_borrow_raw_bytes};
use ibex_heap::{CellHeader, CellKind, ElementsKind};
use ibex_value::Value;
use ibex_vm::Vm;
use ibex_vm::array::{alloc_array, array_get, array_len, array_push};
use ibex_vm::coerce::to_string_val;
use ibex_vm::object::{
    alloc_object_with_proto, alloc_object_with_shape_slots, put_own_prop_unchecked,
};
use ibex_vm::shape::PROP_DEFAULT;
use rusqlite::{Connection, OpenFlags, types::ValueRef};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

pub const OP_SQLITE_OPEN: u16 = 70;
pub const OP_SQLITE_CLOSE: u16 = 71;
pub const OP_SQLITE_EXEC: u16 = 72;
pub const OP_SQLITE_RUN: u16 = 73;
pub const OP_SQLITE_GET: u16 = 74;
pub const OP_SQLITE_ALL: u16 = 75;
pub const OP_SQLITE_PREPARE: u16 = 76;

const MAX_INLINE_ROW_COLS: usize = 32;
const MAX_CACHED_STMTS_PER_CONN: usize = 256;

struct CachedRowLayout {
    col_names: Vec<String>,
    col_atoms: Vec<u32>,
    /// Pre-built `ShapeId` when all column names are distinct and `<= MAX_INLINE_ROW_COLS`,
    /// scoped to `(vm_addr, object_proto_raw)` and verified against `vm.shapes` before reuse.
    vm_addr: usize,
    object_proto_raw: u32,
    shape_id: Option<u32>,
    inline_cap: u16,
}

struct ConnState {
    conn: Connection,
    /// Deduplicated table mapping `stmt_id` -> `(sql, optional CachedRowLayout)` so repeated
    /// `stmt.run/get/all` pass a small integer handle without converting JS SQL strings on every call.
    stmts: Vec<(String, Option<CachedRowLayout>)>,
    /// Reverse lookup to deduplicate identical `db.prepare(sql)` calls and avoid unbounded growth.
    stmt_index: HashMap<String, usize>,
    /// Cached `{ changes, lastInsertRowid }` shape `(vm_addr, object_proto_raw, shape_id)`.
    run_res_shape: (usize, u32, u32),
}

thread_local! {
    static SQLITE_CONNS: RefCell<HashMap<u32, ConnState>> = RefCell::new(HashMap::new());
    static NEXT_CONN_ID: Cell<u32> = const { Cell::new(1) };
}

/// Clear all open SQLite handles when resetting the CLI host.
pub fn reset_sqlite_conns() {
    SQLITE_CONNS.with(|c| c.borrow_mut().clear());
    NEXT_CONN_ID.with(|n| n.set(1));
}

pub fn dispatch_sqlite(vm: &mut Vm, args: &[Value], op: u16) -> Result<Value, Value> {
    match op {
        OP_SQLITE_OPEN => op_open(vm, args),
        OP_SQLITE_CLOSE => op_close(vm, args),
        OP_SQLITE_EXEC => op_exec(vm, args),
        OP_SQLITE_PREPARE => op_prepare(vm, args),
        OP_SQLITE_RUN => op_run(vm, args),
        OP_SQLITE_GET => op_query(vm, args, true),
        OP_SQLITE_ALL => op_query(vm, args, false),
        _ => Ok(Value::UNDEFINED),
    }
}

fn conn_id_arg(vm: &mut Vm, args: &[Value]) -> Result<u32, Value> {
    let raw = args.first().copied().unwrap_or(Value::UNDEFINED);
    let n = raw.as_f64().map(|f| f as i64).unwrap_or(-1);
    if n <= 0 || n > u32::MAX as i64 {
        return Err(throw_io(vm, "ERR_SQLITE_ERROR: invalid database handle"));
    }
    Ok(n as u32)
}

/// Pre-coerced SQLite parameter value for object/non-ASCII inputs that may invoke JS `toString` /
/// `@@toPrimitive` (coerced BEFORE borrowing `SQLITE_CONNS` so re-entrant JS cannot trigger a
/// `RefCell` borrow panic!).
enum CoercedParam {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Blob(Vec<u8>),
}

/// Check whether `val` can be bound directly without running JS user code or allocating.
#[inline]
fn is_direct_bindable(vm: &Vm, val: Value) -> bool {
    if val.is_null() || val.is_undefined() || val.as_bool().is_some() || val.as_f64().is_some() {
        return true;
    }
    if val.is_string() {
        return true;
    }
    if let Ok(Some(_)) = try_borrow_raw_bytes(vm, val) {
        return true;
    }
    false
}

/// Coerce any JS value into an owned `CoercedParam` (safe to invoke user JS `toString`).
fn coerce_js_param(vm: &mut Vm, val: Value) -> Result<CoercedParam, Value> {
    if val.is_null() || val.is_undefined() {
        return Ok(CoercedParam::Null);
    }
    if let Some(b) = val.as_bool() {
        return Ok(CoercedParam::Bool(b));
    }
    if let Some(f) = val.as_f64() {
        if f.is_finite()
            && f.fract() == 0.0
            && f >= (i64::MIN as f64)
            && f <= (i64::MAX as f64)
        {
            return Ok(CoercedParam::Int(f as i64));
        }
        return Ok(CoercedParam::Float(f));
    }
    if val.is_string() {
        let s = to_string_val(vm, val)?;
        return Ok(CoercedParam::Text(s));
    }
    match try_borrow_raw_bytes(vm, val) {
        Ok(Some(b)) => return Ok(CoercedParam::Blob(b.to_vec())),
        Err(e) => return Err(throw_io(vm, e)),
        Ok(None) => {}
    }
    let s = to_string_val(vm, val)?;
    Ok(CoercedParam::Text(s))
}

#[inline]
fn bind_coerced_param(
    vm: &mut Vm,
    stmt: &mut rusqlite::Statement<'_>,
    idx: usize,
    p: &CoercedParam,
) -> Result<(), Value> {
    let res = match p {
        CoercedParam::Null => stmt.raw_bind_parameter(idx, rusqlite::types::Null),
        CoercedParam::Bool(b) => stmt.raw_bind_parameter(idx, if *b { 1i64 } else { 0i64 }),
        CoercedParam::Int(i) => stmt.raw_bind_parameter(idx, *i),
        CoercedParam::Float(f) => stmt.raw_bind_parameter(idx, *f),
        CoercedParam::Text(s) => stmt.raw_bind_parameter(idx, s.as_str()),
        CoercedParam::Blob(b) => stmt.raw_bind_parameter(idx, b.as_slice()),
    };
    res.map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}")))
}

/// Bind a primitive/string/buffer JS value directly onto `stmt` with zero allocations and zero
/// JS user-code re-entrancy (`is_direct_bindable` must hold, or detached buffers return error).
#[inline]
fn bind_js_value_no_reentry(
    vm: &mut Vm,
    stmt: &mut rusqlite::Statement<'_>,
    idx: usize,
    val: Value,
) -> Result<(), Value> {
    if val.is_null() || val.is_undefined() {
        return stmt
            .raw_bind_parameter(idx, rusqlite::types::Null)
            .map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}")));
    }
    if let Some(b) = val.as_bool() {
        return stmt
            .raw_bind_parameter(idx, if b { 1i64 } else { 0i64 })
            .map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}")));
    }
    if let Some(f) = val.as_f64() {
        if f.is_finite()
            && f.fract() == 0.0
            && f >= (i64::MIN as f64)
            && f <= (i64::MAX as f64)
        {
            return stmt
                .raw_bind_parameter(idx, f as i64)
                .map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}")));
        }
        return stmt
            .raw_bind_parameter(idx, f)
            .map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}")));
    }
    if val.is_string() {
        if let Some(ptr) = val.as_ptr() {
            let (bytes, is_two_byte, _, _) = unsafe { ibex_vm::string::string_parts(&vm.heap, ptr) };
            if !is_two_byte && ibex_vm::string::is_all_ascii(bytes) {
                // SAFETY: all bytes < 0x80 -> valid UTF-8; rusqlite binds with SQLITE_TRANSIENT.
                let s = unsafe { core::str::from_utf8_unchecked(bytes) };
                return stmt
                    .raw_bind_parameter(idx, s)
                    .map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}")));
            }
        }
        // String -> UTF-8 conversion in `to_string_val` cannot execute JS callbacks.
        let s = to_string_val(vm, val)?;
        return stmt
            .raw_bind_parameter(idx, s.as_str())
            .map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}")));
    }
    match try_borrow_raw_bytes(vm, val) {
        Ok(Some(b)) => stmt
            .raw_bind_parameter(idx, b)
            .map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}"))),
        Err(e) => Err(throw_io(vm, e)),
        Ok(None) => Err(throw_io(vm, "ERR_SQLITE_ERROR: unexpected non-primitive parameter")),
    }
}

/// Prepared binding payload built BEFORE borrowing `SQLITE_CONNS`:
/// - `DirectZero` / `DirectPos` / `DirectArr`: zero heap allocation when all args are direct-bindable
///   (primitives, strings, TypedArrays, DataViews, ArrayBuffers).
/// - `OwnedPos` / `OwnedNamed`: pre-coerced outside `SQLITE_CONNS` borrow whenever any object
///   parameter could execute user JS (`toString` / `@@toPrimitive`), preventing `RefCell` re-entrancy!
enum PreparedParams {
    DirectZero,
    DirectOne(Value),
    DirectSlice,
    DirectArr(Value, usize),
    OwnedPos(Vec<CoercedParam>),
    OwnedNamed(Vec<(String, CoercedParam)>),
}

fn prepare_params_before_borrow(vm: &mut Vm, args: &[Value]) -> Result<PreparedParams, Value> {
    const MAX_SQLITE_PARAMS: usize = 32_766;
    let mode_val = args.get(2).copied().unwrap_or(Value::UNDEFINED);
    let mode = if let Some(n) = mode_val.as_f64() {
        n as i32
    } else if mode_val == Value::TRUE {
        4
    } else {
        3
    };
    match mode {
        0 => Ok(PreparedParams::DirectZero),
        1 => {
            let v0 = args.get(3).copied().unwrap_or(Value::UNDEFINED);
            if is_direct_bindable(vm, v0) {
                Ok(PreparedParams::DirectOne(v0))
            } else {
                Ok(PreparedParams::OwnedPos(vec![coerce_js_param(vm, v0)?]))
            }
        }
        2 => {
            let pcount = args.len().saturating_sub(3);
            if args[3..3 + pcount].iter().all(|&v| is_direct_bindable(vm, v)) {
                Ok(PreparedParams::DirectSlice)
            } else {
                let mut scope = vm.root_scope();
                let h_args = scope.root_slice(&args[3..3 + pcount]);
                let mut out = Vec::with_capacity(pcount);
                for i in 0..pcount {
                    let v = scope.slice_get(h_args, i);
                    out.push(coerce_js_param(scope.vm(), v)?);
                }
                Ok(PreparedParams::OwnedPos(out))
            }
        }
        4 => {
            let keys_val = args.get(3).copied().unwrap_or(Value::UNDEFINED);
            let vals_val = args.get(4).copied().unwrap_or(Value::UNDEFINED);
            let Some(vals_ptr) = vals_val.as_ptr().filter(|_| vals_val.is_object()) else {
                return Ok(PreparedParams::DirectZero);
            };
            let vals_kind = unsafe { (*(vm.heap.ptr_to_raw(vals_ptr) as *const CellHeader)).kind() };
            if vals_kind != Some(CellKind::Array) {
                return Err(throw_io(
                    vm,
                    "ERR_SQLITE_ERROR: named parameter values must be an Array",
                ));
            }
            let Some(keys_ptr) = keys_val.as_ptr().filter(|_| keys_val.is_object()) else {
                return Err(throw_io(
                    vm,
                    "ERR_SQLITE_ERROR: missing named parameter keys",
                ));
            };
            let keys_kind = unsafe { (*(vm.heap.ptr_to_raw(keys_ptr) as *const CellHeader)).kind() };
            if keys_kind != Some(CellKind::Array) {
                return Err(throw_io(
                    vm,
                    "ERR_SQLITE_ERROR: named parameter keys must be an Array",
                ));
            }
            let len = array_len(vm, vals_ptr);
            if len > MAX_SQLITE_PARAMS {
                return Err(throw_io(
                    vm,
                    "ERR_SQLITE_ERROR: parameter count exceeds SQLite limit (32766)",
                ));
            }
            let mut scope = vm.root_scope();
            let h_vals = scope.root(vals_val);
            let h_keys = scope.root(keys_val);
            let mut pairs = Vec::with_capacity(len);
            for i in 0..len {
                let k_ptr = scope.get_ptr(h_keys);
                let v_ptr = scope.get_ptr(h_vals);
                let kv = array_get(scope.vm_ref(), k_ptr, i);
                let vv = array_get(scope.vm_ref(), v_ptr, i);
                let h_vv = scope.root(vv);
                let name = to_string_val(scope.vm(), kv)?;
                let vv_live = scope.get(h_vv);
                let coerced = coerce_js_param(scope.vm(), vv_live)?;
                pairs.push((name, coerced));
            }
            Ok(PreparedParams::OwnedNamed(pairs))
        }
        _ => {
            let vals_val = args.get(4).copied().unwrap_or(Value::UNDEFINED);
            if vals_val.is_undefined() || vals_val.is_null() {
                return Ok(PreparedParams::DirectZero);
            }
            let Some(vals_ptr) = vals_val.as_ptr().filter(|_| vals_val.is_object()) else {
                return Ok(PreparedParams::DirectZero);
            };
            let vals_kind = unsafe { (*(vm.heap.ptr_to_raw(vals_ptr) as *const CellHeader)).kind() };
            if vals_kind != Some(CellKind::Array) {
                return Err(throw_io(vm, "ERR_SQLITE_ERROR: parameters must be an Array"));
            }
            let len = array_len(vm, vals_ptr);
            if len > MAX_SQLITE_PARAMS {
                return Err(throw_io(
                    vm,
                    "ERR_SQLITE_ERROR: parameter count exceeds SQLite limit (32766)",
                ));
            }
            let mut all_direct = true;
            for i in 0..len {
                let vv = array_get(vm, vals_ptr, i);
                if !is_direct_bindable(vm, vv) {
                    all_direct = false;
                    break;
                }
            }
            if all_direct {
                Ok(PreparedParams::DirectArr(vals_val, len))
            } else {
                let mut scope = vm.root_scope();
                let h_vals = scope.root(vals_val);
                let mut out = Vec::with_capacity(len);
                for i in 0..len {
                    let v_ptr = scope.get_ptr(h_vals);
                    let vv = array_get(scope.vm_ref(), v_ptr, i);
                    out.push(coerce_js_param(scope.vm(), vv)?);
                }
                Ok(PreparedParams::OwnedPos(out))
            }
        }
    }
}

fn bind_prepared_params(
    vm: &mut Vm,
    stmt: &mut rusqlite::Statement<'_>,
    args: &[Value],
    params: &PreparedParams,
) -> Result<(), Value> {
    match params {
        PreparedParams::DirectZero => Ok(()),
        PreparedParams::DirectOne(v0) => bind_js_value_no_reentry(vm, stmt, 1, *v0),
        PreparedParams::DirectSlice => {
            let pcount = args.len().saturating_sub(3);
            for (i, &v) in args[3..3 + pcount].iter().enumerate() {
                bind_js_value_no_reentry(vm, stmt, i + 1, v)?;
            }
            Ok(())
        }
        PreparedParams::DirectArr(vals_val, len) => {
            let vals_ptr = vals_val.as_ptr().unwrap();
            for i in 0..*len {
                let vv = array_get(vm, vals_ptr, i);
                bind_js_value_no_reentry(vm, stmt, i + 1, vv)?;
            }
            Ok(())
        }
        PreparedParams::OwnedPos(list) => {
            for (i, p) in list.iter().enumerate() {
                bind_coerced_param(vm, stmt, i + 1, p)?;
            }
            Ok(())
        }
        PreparedParams::OwnedNamed(pairs) => {
            for (name, val) in pairs {
                let param_idx =
                    if name.starts_with(':') || name.starts_with('@') || name.starts_with('$') {
                        stmt.parameter_index(name)
                    } else {
                        let mut found = Ok(None);
                        for prefix in [':', '@', '$'] {
                            let candidate = format!("{prefix}{name}");
                            match stmt.parameter_index(&candidate) {
                                Ok(Some(idx)) => {
                                    found = Ok(Some(idx));
                                    break;
                                }
                                Ok(None) => {}
                                Err(e) => {
                                    found = Err(e);
                                    break;
                                }
                            }
                        }
                        found
                    }
                    .map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}")))?;
                if let Some(pidx) = param_idx {
                    bind_coerced_param(vm, stmt, pidx, val)?;
                }
            }
            Ok(())
        }
    }
}

#[inline]
fn value_ref_to_js(vm: &mut Vm, val: ValueRef<'_>) -> Result<Value, Value> {
    match val {
        ValueRef::Null => Ok(Value::NULL),
        ValueRef::Integer(i) => {
            if let Ok(i32_v) = i32::try_from(i) {
                Ok(Value::from_i32(i32_v))
            } else {
                Ok(Value::from_f64(i as f64))
            }
        }
        ValueRef::Real(f) => Ok(Value::from_f64(f)),
        ValueRef::Text(bytes) => {
            if ibex_vm::string::is_all_ascii(bytes) {
                vm.alloc_ascii_fast(bytes)
                    .map(Value::from_string)
                    .map_err(|_| throw_io(vm, "Out of memory allocating SQLite text"))
            } else {
                let s = String::from_utf8_lossy(bytes);
                alloc_str_val(vm, &s)
            }
        }
        ValueRef::Blob(bytes) => alloc_u8_array(vm, bytes.to_vec()),
    }
}

fn is_valid_cached_shape(vm: &Vm, sh: u32, col_atoms: &[u32]) -> bool {
    if !vm.shapes.is_valid_id(sh) || vm.shapes.is_dict(sh) {
        return false;
    }
    if vm.shapes.get(sh).prop_count as usize != col_atoms.len() {
        return false;
    }
    for (slot_idx, &atom) in col_atoms.iter().enumerate() {
        let Some(desc) = vm.shapes.lookup(sh, atom) else {
            return false;
        };
        if desc.slot as usize != slot_idx {
            return false;
        }
    }
    true
}

fn build_row_layout(vm: &mut Vm, col_names: Vec<String>) -> CachedRowLayout {
    let col_atoms: Vec<u32> = col_names
        .iter()
        .map(|c| vm.roots.atoms.intern(c))
        .collect();
    let distinct = col_atoms.len() <= MAX_INLINE_ROW_COLS && {
        let mut ok = true;
        for i in 0..col_atoms.len() {
            if col_atoms[..i].contains(&col_atoms[i]) {
                ok = false;
                break;
            }
        }
        ok
    };
    let inline_cap = (col_atoms.len().max(2)).min(u16::MAX as usize) as u16;
    let shape_id = if distinct {
        let mut sh = vm.shapes.root_shape_id();
        let mut ok = true;
        for &atom in &col_atoms {
            let Some((next_sh, _slot)) = vm.shapes.transition_add(sh, atom, PROP_DEFAULT) else {
                ok = false;
                break;
            };
            if vm.shapes.is_dict(next_sh) {
                ok = false;
                break;
            }
            sh = next_sh;
        }
        ok.then_some(sh)
    } else {
        None
    };
    CachedRowLayout {
        col_names,
        col_atoms,
        vm_addr: vm as *const Vm as usize,
        object_proto_raw: vm.roots.intrinsics.object_proto.raw(),
        shape_id,
        inline_cap,
    }
}

fn ensure_row_layout_for_row<'a>(
    vm: &mut Vm,
    slot: &'a mut Option<CachedRowLayout>,
    row: &rusqlite::Row<'_>,
) -> &'a CachedRowLayout {
    let stmt = row.as_ref();
    let vm_addr = vm as *const Vm as usize;
    let proto_raw = vm.roots.intrinsics.object_proto.raw();
    let col_count = stmt.column_count();
    let hit = slot.as_ref().is_some_and(|l| {
        l.vm_addr == vm_addr
            && l.object_proto_raw == proto_raw
            && l.col_names.len() == col_count
            && l.col_names
                .iter()
                .enumerate()
                .all(|(i, n)| stmt.column_name(i).ok() == Some(n.as_str()))
            && l.shape_id
                .is_none_or(|sh| is_valid_cached_shape(vm, sh, &l.col_atoms))
    });
    if !hit {
        let col_names: Vec<String> = stmt.column_names().map(str::to_owned).collect();
        *slot = Some(build_row_layout(vm, col_names));
    }
    slot.as_ref().unwrap()
}

fn op_prepare(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let id = conn_id_arg(vm, args)?;
    let sql = to_string_val(vm, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let stmt_id = SQLITE_CONNS.with(|c| -> Result<Option<usize>, String> {
        let mut map = c.borrow_mut();
        let Some(st) = map.get_mut(&id) else {
            return Err("database is not open".to_string());
        };
        // Validate syntax immediately on `db.prepare(sql)` (matching Node `node:sqlite`) and warm cache.
        let _ = st.conn.prepare_cached(&sql).map_err(|e| e.to_string())?;
        if let Some(&existing) = st.stmt_index.get(&sql) {
            return Ok(Some(existing));
        }
        // Bound per-connection statement table growth; dynamic one-off SQL beyond the cap
        // falls back transparently to passing the SQL string from JS `StatementSync`.
        if st.stmts.len() >= MAX_CACHED_STMTS_PER_CONN {
            return Ok(None);
        }
        let idx = st.stmts.len();
        st.stmt_index.insert(sql.clone(), idx);
        st.stmts.push((sql, None));
        Ok(Some(idx))
    });
    match stmt_id {
        Ok(Some(idx)) => Ok(Value::from_f64(idx as f64)),
        Ok(None) => Ok(Value::NULL),
        Err(e) => Err(throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}"))),
    }
}

fn materialize_row(
    vm: &mut Vm,
    row: &rusqlite::Row<'_>,
    layout: &CachedRowLayout,
) -> Result<Value, Value> {
    if let Some(shape_id) = layout.shape_id {
        return materialize_row_preshaped(vm, row, layout, shape_id);
    }
    let proto = vm.roots.intrinsics.object_proto;
    let obj = alloc_object_with_proto(vm, proto, layout.inline_cap)
        .map_err(|_| throw_io(vm, "Out of memory allocating SQLite row"))?;
    let mut scope = vm.root_scope();
    let h_obj = scope.root(Value::from_object(obj));
    for (i, &atom) in layout.col_atoms.iter().enumerate() {
        let vref = row
            .get_ref(i)
            .map_err(|e| throw_io(scope.vm(), &format!("ERR_SQLITE_ERROR: {e}")))?;
        let jv = value_ref_to_js(scope.vm(), vref)?;
        let ptr = scope.get_ptr(h_obj);
        put_own_prop_unchecked(scope.vm(), ptr, atom, jv)
            .map_err(|_| throw_io(scope.vm(), "Out of memory setting SQLite column"))?;
    }
    Ok(scope.get(h_obj))
}

fn materialize_row_preshaped(
    vm: &mut Vm,
    row: &rusqlite::Row<'_>,
    layout: &CachedRowLayout,
    shape_id: u32,
) -> Result<Value, Value> {
    let col_count = layout.col_atoms.len();
    let mut scope = vm.root_scope();
    let mut handles: [Option<ibex_vm::Handle<'_>>; MAX_INLINE_ROW_COLS] = [None; MAX_INLINE_ROW_COLS];
    for (i, slot) in handles.iter_mut().enumerate().take(col_count) {
        let vref = row
            .get_ref(i)
            .map_err(|e| throw_io(scope.vm(), &format!("ERR_SQLITE_ERROR: {e}")))?;
        let jv = value_ref_to_js(scope.vm(), vref)?;
        *slot = Some(scope.root(jv));
    }
    let mut live_vals = [Value::UNDEFINED; MAX_INLINE_ROW_COLS];
    for i in 0..col_count {
        live_vals[i] = scope.get(handles[i].unwrap());
    }
    let proto = scope.vm_ref().roots.intrinsics.object_proto;
    let obj = alloc_object_with_shape_slots(
        scope.vm(),
        proto,
        shape_id,
        layout.inline_cap,
        &live_vals[..col_count],
    )
    .map_err(|_| throw_io(scope.vm(), "Out of memory allocating SQLite row"))?;
    Ok(Value::from_object(obj))
}

fn op_open(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let read_only = args.get(1).copied().unwrap_or(Value::FALSE) == Value::TRUE;

    let conn = if path == ":memory:" {
        Connection::open_in_memory()
    } else {
        let flags = if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
        };
        Connection::open_with_flags(&path, flags)
    }
    .map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}")))?;
    conn.set_prepared_statement_cache_capacity(64);

    let id = NEXT_CONN_ID.with(|n| {
        let cur = n.get();
        n.set(cur.wrapping_add(1).max(1));
        cur
    });
    SQLITE_CONNS.with(|c| {
        c.borrow_mut().insert(
            id,
            ConnState {
                conn,
                stmts: Vec::new(),
                stmt_index: HashMap::new(),
                run_res_shape: (0, 0, 0),
            },
        );
    });
    Ok(Value::from_i32(id as i32))
}

fn op_close(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let id = conn_id_arg(vm, args)?;
    SQLITE_CONNS.with(|c| {
        c.borrow_mut().remove(&id);
    });
    Ok(Value::UNDEFINED)
}

fn op_exec(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let id = conn_id_arg(vm, args)?;
    let sql = to_string_val(vm, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
    let res = SQLITE_CONNS.with(|c| {
        let mut map = c.borrow_mut();
        let Some(st) = map.get_mut(&id) else {
            return Err("database is not open".to_string());
        };
        for (_, layout) in &mut st.stmts {
            *layout = None;
        }
        st.conn.execute_batch(&sql).map_err(|e| e.to_string())
    });
    match res {
        Ok(()) => Ok(Value::UNDEFINED),
        Err(e) => Err(throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}"))),
    }
}

fn op_run(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let id = conn_id_arg(vm, args)?;
    let stmt_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let stmt_idx_opt = stmt_arg.as_f64().map(|n| n as usize);
    let fallback_sql = if stmt_idx_opt.is_none() {
        Some(to_string_val(vm, stmt_arg)?)
    } else {
        None
    };
    // Coerce any object parameters BEFORE borrowing `SQLITE_CONNS` (prevents RefCell re-entrancy panic!).
    let prepared = prepare_params_before_borrow(vm, args)?;
    let vm_addr = vm as *const Vm as usize;
    let proto_raw = vm.roots.intrinsics.object_proto.raw();

    let (changes, last_id, cached_sh) = SQLITE_CONNS.with(|c| {
        let map = c.borrow();
        let Some(st) = map.get(&id) else {
            return Err(throw_io(vm, "ERR_SQLITE_ERROR: database is not open"));
        };
        let sql_ref: &str = if let Some(idx) = stmt_idx_opt {
            let Some((s, _)) = st.stmts.get(idx) else {
                return Err(throw_io(vm, "ERR_SQLITE_ERROR: invalid statement handle"));
            };
            s.as_str()
        } else {
            fallback_sql.as_deref().unwrap_or("")
        };
        let mut stmt = st
            .conn
            .prepare_cached(sql_ref)
            .map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}")))?;
        bind_prepared_params(vm, &mut stmt, args, &prepared)?;
        let changes = stmt
            .raw_execute()
            .map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}")))?;
        let last_id = st.conn.last_insert_rowid();
        Ok((changes, last_id, st.run_res_shape))
    })?;

    // Reuse cached `{ changes, lastInsertRowid }` shape verified against `vm.shapes`.
    let a_ch = vm.roots.atoms.intern("changes");
    let a_li = vm.roots.atoms.intern("lastInsertRowid");
    let sh2 = if cached_sh.0 == vm_addr
        && cached_sh.1 == proto_raw
        && cached_sh.2 != 0
        && is_valid_cached_shape(vm, cached_sh.2, &[a_ch, a_li])
    {
        Some(cached_sh.2)
    } else {
        let root_sh = vm.shapes.root_shape_id();
        let computed = vm
            .shapes
            .transition_add(root_sh, a_ch, PROP_DEFAULT)
            .and_then(|(sh1, _)| vm.shapes.transition_add(sh1, a_li, PROP_DEFAULT))
            .map(|(sh2, _)| sh2)
            .filter(|&sh2| !vm.shapes.is_dict(sh2));
        if let Some(sh) = computed {
            SQLITE_CONNS.with(|c| {
                if let Some(st) = c.borrow_mut().get_mut(&id) {
                    st.run_res_shape = (vm_addr, proto_raw, sh);
                }
            });
        }
        computed
    };
    if let Some(sh) = sh2 {
        let proto = vm.roots.intrinsics.object_proto;
        let obj = alloc_object_with_shape_slots(
            vm,
            proto,
            sh,
            2,
            &[
                Value::from_f64(changes as f64),
                Value::from_f64(last_id as f64),
            ],
        )
        .map_err(|_| throw_io(vm, "Out of memory allocating SQLite run result"))?;
        return Ok(Value::from_object(obj));
    }

    let obj = alloc_object_with_proto(vm, vm.roots.intrinsics.object_proto, 2)
        .map_err(|_| throw_io(vm, "Out of memory allocating SQLite run result"))?;
    let r_obj = vm.push_root(Value::from_object(obj));
    set_prop(vm, r_obj, "changes", Value::from_f64(changes as f64))
        .inspect_err(|_| vm.pop_roots(r_obj))?;
    set_prop(vm, r_obj, "lastInsertRowid", Value::from_f64(last_id as f64))
        .inspect_err(|_| vm.pop_roots(r_obj))?;
    let out = vm.root_at(r_obj);
    vm.pop_roots(r_obj);
    Ok(out)
}

fn op_query(vm: &mut Vm, args: &[Value], single: bool) -> Result<Value, Value> {
    let id = conn_id_arg(vm, args)?;
    let stmt_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let stmt_idx_opt = stmt_arg.as_f64().map(|n| n as usize);
    let fallback_sql = if stmt_idx_opt.is_none() {
        Some(to_string_val(vm, stmt_arg)?)
    } else {
        None
    };
    // Coerce any object parameters BEFORE borrowing `SQLITE_CONNS` (prevents RefCell re-entrancy panic!).
    let prepared = prepare_params_before_borrow(vm, args)?;

    // Stream rows directly from SQLite into pre-shaped JS objects without buffering
    // intermediate `Vec<Vec<SqlValue>>` or re-hashing SQL strings (`LLP 0031` Slice 1B + Wave 2).
    SQLITE_CONNS.with(|c| {
        let mut map = c.borrow_mut();
        let Some(st) = map.get_mut(&id) else {
            return Err(throw_io(vm, "ERR_SQLITE_ERROR: database is not open"));
        };
        let mut temp_layout: Option<CachedRowLayout> = None;
        let (sql_ref, layout_slot): (&str, &mut Option<CachedRowLayout>) =
            if let Some(idx) = stmt_idx_opt {
                let Some((s, slot)) = st.stmts.get_mut(idx) else {
                    return Err(throw_io(vm, "ERR_SQLITE_ERROR: invalid statement handle"));
                };
                (s.as_str(), slot)
            } else {
                (fallback_sql.as_deref().unwrap_or(""), &mut temp_layout)
            };
        let mut stmt = st
            .conn
            .prepare_cached(sql_ref)
            .map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}")))?;
        bind_prepared_params(vm, &mut stmt, args, &prepared)?;
        let mut rows = stmt.raw_query();

        if single {
            return match rows
                .next()
                .map_err(|e| throw_io(vm, &format!("ERR_SQLITE_ERROR: {e}")))?
            {
                Some(row) => {
                    // Build/validate layout AFTER the first `sqlite3_step` so post-`ALTER TABLE`
                    // schema recompilation is reflected immediately on `SELECT *`!
                    let layout = ensure_row_layout_for_row(vm, layout_slot, row);
                    materialize_row(vm, row, layout)
                }
                None => Ok(Value::UNDEFINED),
            };
        }

        let arr = alloc_array(vm, 0, ElementsKind::PackedValues)
            .map_err(|_| throw_io(vm, "Out of memory allocating SQLite rows array"))?;
        let mut scope = vm.root_scope();
        let h_arr = scope.root(Value::from_object(arr));
        let mut layout_ready = false;
        while let Some(row) = rows
            .next()
            .map_err(|e| throw_io(scope.vm(), &format!("ERR_SQLITE_ERROR: {e}")))?
        {
            if !layout_ready {
                let _ = ensure_row_layout_for_row(scope.vm(), layout_slot, row);
                layout_ready = true;
            }
            let layout = layout_slot.as_ref().unwrap();
            let obj = materialize_row(scope.vm(), row, layout)?;
            let arr_ptr = scope.get_ptr(h_arr);
            array_push(scope.vm(), arr_ptr, obj)
                .map_err(|_| throw_io(scope.vm(), "Out of memory pushing SQLite row"))?;
        }
        Ok(scope.get(h_arr))
    })
}
