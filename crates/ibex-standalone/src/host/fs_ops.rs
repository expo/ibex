//! Tier 1 OS filesystem host operations with faithful Node `err.code` (`LLP 0019`).

use super::{
    EMBEDDED_VFS, alloc_str_array, alloc_str_val, alloc_u8_array, set_prop, throw_errno, throw_io,
    with_bytes,
};
use ibex_heap::ElementsKind;
use ibex_value::Value;
use ibex_vm::Vm;
use ibex_vm::array::{alloc_array, array_push};
use ibex_vm::coerce::to_string_val;
use ibex_vm::object::{
    alloc_object_with_proto, alloc_object_with_shape_slots, put_own_prop_unchecked,
    root_shape_for_proto,
};
use ibex_vm::shape::PROP_DEFAULT;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

pub const OP_FS_READ_FILE: u16 = 10;
pub const OP_FS_WRITE_FILE: u16 = 11;
pub const OP_FS_APPEND_FILE: u16 = 12;
pub const OP_FS_EXISTS: u16 = 13;
pub const OP_FS_STAT: u16 = 14;
pub const OP_FS_READDIR: u16 = 15;
pub const OP_FS_MKDIR: u16 = 16;
pub const OP_FS_RM: u16 = 17;
pub const OP_FS_REALPATH: u16 = 18;
pub const OP_FS_RENAME: u16 = 19;
pub const OP_FS_COPY_FILE: u16 = 20;
pub const OP_FS_ACCESS: u16 = 21;
pub const OP_FS_MKDTEMP: u16 = 25;
pub const OP_FS_CHMOD: u16 = 26;
pub const OP_FS_SYMLINK: u16 = 27;
pub const OP_FS_READLINK: u16 = 28;
pub const OP_FS_OPEN: u16 = 40;
pub const OP_FS_READ_FD: u16 = 41;
pub const OP_FS_WRITE_FD: u16 = 42;
pub const OP_FS_CLOSE_FD: u16 = 43;
pub const OP_FS_FSTAT: u16 = 44;
pub const OP_FS_READ_FILE_UTF8: u16 = 47;

thread_local! {
    static FD_TABLE: RefCell<(i32, HashMap<i32, File>)> = RefCell::new((10, HashMap::new()));
}

pub fn reset_fd_table() {
    FD_TABLE.with(|t| {
        let mut t = t.borrow_mut();
        t.0 = 10;
        t.1.clear();
    });
}

static MKDTEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn collect_readdir(
    root: &Path,
    dir: &Path,
    recursive: bool,
    out: &mut Vec<(String, String, bool, bool, bool)>,
) -> io::Result<()> {
    // Hoist the directory's parent string once per directory instead of re-allocating it on every file!
    let dir_str = dir.to_string_lossy().into_owned();
    let rel_prefix = if recursive {
        dir.strip_prefix(root)
            .ok()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_string_lossy().into_owned())
    } else {
        None
    };
    let mut subdirs: Vec<std::path::PathBuf> = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let ft = entry.file_type()?;
        let is_file = ft.is_file();
        let is_dir = ft.is_dir();
        let is_sym = ft.is_symlink();
        let fname = entry.file_name();
        let fname_s = fname.to_string_lossy();
        let name = match rel_prefix.as_deref() {
            Some(pref) => {
                let mut s = String::with_capacity(pref.len() + 1 + fname_s.len());
                s.push_str(pref);
                s.push(std::path::MAIN_SEPARATOR);
                s.push_str(&fname_s);
                s
            }
            None => fname_s.into_owned(),
        };
        out.push((name, dir_str.clone(), is_file, is_dir, is_sym));
        if recursive && is_dir && !is_sym {
            subdirs.push(entry.path());
        }
    }
    for sub in subdirs {
        collect_readdir(root, &sub, true, out)?;
    }
    Ok(())
}

#[cfg(unix)]
fn read_fd_into_vec_tail(fd: libc::c_int, initial: &[u8]) -> io::Result<Vec<u8>> {
    let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
    let st_ok = unsafe { libc::fstat(fd, st.as_mut_ptr()) } == 0;
    let remaining_hint = if st_ok {
        let st = unsafe { st.assume_init() };
        if (st.st_mode & libc::S_IFMT) == libc::S_IFDIR {
            return Err(io::Error::from_raw_os_error(libc::EISDIR));
        }
        if (st.st_mode & libc::S_IFMT) == libc::S_IFREG && st.st_size > initial.len() as libc::off_t
        {
            (st.st_size as usize).saturating_sub(initial.len())
        } else {
            0
        }
    } else {
        0
    };

    let mut buf = Vec::new();
    let target_cap = initial.len().saturating_add(remaining_hint);
    if target_cap > 0 {
        buf.try_reserve_exact(target_cap)
            .map_err(|_| io::Error::new(io::ErrorKind::OutOfMemory, "out of memory reading file"))?;
    }
    buf.extend_from_slice(initial);

    // Read into spare capacity via raw `libc::read` and advance `len` strictly AFTER each read
    // so `buf` never exposes uninitialized bytes as initialized.
    if remaining_hint > 0 {
        let mut to_read = remaining_hint;
        while to_read > 0 {
            let cur_len = buf.len();
            let n = unsafe {
                libc::read(
                    fd,
                    buf.as_mut_ptr().add(cur_len) as *mut libc::c_void,
                    to_read,
                )
            };
            if n > 0 {
                let n = n as usize;
                // SAFETY: `libc::read` initialized `cur_len..cur_len + n` within reserved capacity.
                unsafe { buf.set_len(cur_len + n) };
                to_read -= n;
            } else if n == 0 {
                return Ok(buf);
            } else {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
        }
    }

    // Drain to EOF (handles files that grew after `fstat`, FIFOs, `/proc/*`, and special files).
    let mut chunk = [0u8; 4096];
    loop {
        let n = unsafe { libc::read(fd, chunk.as_mut_ptr() as *mut libc::c_void, chunk.len()) };
        if n > 0 {
            buf.extend_from_slice(&chunk[..n as usize]);
        } else if n == 0 {
            break;
        } else {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
    }
    Ok(buf)
}

/// Read a file on Unix in one `open`, using a caller-owned zero-heap-allocation 8 KiB stack buffer
/// for small files and seamlessly continuing on the SAME open fd if the file/pipe exceeds 8 KiB
/// (never closing and reopening, which would drop the first 8 KiB on FIFOs/pipes or race renames!).
#[cfg(unix)]
fn read_file_stack_or_heap(path: &str, stack_buf: &mut [u8; 8192]) -> io::Result<Result<usize, Vec<u8>>> {
    use std::ffi::CString;
    let Ok(c_path) = CString::new(path) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path contains NUL byte",
        ));
    };
    let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut off = 0usize;
    let res = loop {
        let n = unsafe {
            libc::read(
                fd,
                stack_buf.as_mut_ptr().add(off) as *mut libc::c_void,
                stack_buf.len() - off,
            )
        };
        if n > 0 {
            off += n as usize;
            if off == stack_buf.len() {
                // Keep the SAME open fd and continue reading into a `Vec<u8>` seeded with `stack_buf`.
                break read_fd_into_vec_tail(fd, stack_buf).map(Err);
            }
        } else if n == 0 {
            break Ok(Ok(off));
        } else {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            break Err(e);
        }
    };
    unsafe { libc::close(fd) };
    res
}

/// Fast exact-size file reader avoiding `fs::read`'s extra zero-fill & reallocs on large files
/// while keeping every exposed byte strictly initialized.
fn read_file_fast(path: &str) -> io::Result<Vec<u8>> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        let Ok(c_path) = CString::new(path) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path contains NUL byte",
            ));
        };
        let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let res = read_fd_into_vec_tail(fd, &[]);
        unsafe { libc::close(fd) };
        res
    }
    #[cfg(not(unix))]
    {
        let mut f = File::open(path)?;
        let len = f
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| usize::try_from(m.len()).ok())
            .unwrap_or(0);
        let mut buf = Vec::new();
        if len > 0 {
            buf.try_reserve_exact(len)
                .map_err(|_| io::Error::new(io::ErrorKind::OutOfMemory, "out of memory reading file"))?;
        }
        f.read_to_end(&mut buf)?;
        Ok(buf)
    }
}

pub fn dispatch_fs(vm: &mut Vm, args: &[Value], op: u16) -> Result<Value, Value> {
    match op {
        OP_FS_READ_FILE => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            if let Some(vfs_bytes) =
                EMBEDDED_VFS.with(|v| v.borrow().read_file(&path).map(|b| b.to_vec()))
            {
                return alloc_u8_array(vm, vfs_bytes);
            }
            if EMBEDDED_VFS.with(|v| matches!(v.borrow().stat(&path), Some((_, true)))) {
                return Err(throw_errno(
                    vm,
                    &io::Error::from_raw_os_error(libc::EISDIR),
                    "read",
                    Some(&path),
                ));
            }
            let bytes =
                read_file_fast(&path).map_err(|e| throw_errno(vm, &e, "open", Some(&path)))?;
            alloc_u8_array(vm, bytes)
        }
        OP_FS_READ_FILE_UTF8 => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            if let Some(res) = EMBEDDED_VFS.with(|v| {
                v.borrow().read_file(&path).map(|b| {
                    if b.is_ascii() {
                        Ok(b.to_vec())
                    } else {
                        Err(String::from_utf8_lossy(b).into_owned())
                    }
                })
            }) {
                return match res {
                    Ok(ascii) => vm
                        .alloc_ascii_owned(ascii)
                        .map(Value::from_string)
                        .map_err(|_| throw_io(vm, "Out of memory allocating string")),
                    Err(s) => alloc_str_val(vm, &s),
                };
            }
            if EMBEDDED_VFS.with(|v| matches!(v.borrow().stat(&path), Some((_, true)))) {
                return Err(throw_errno(
                    vm,
                    &io::Error::from_raw_os_error(libc::EISDIR),
                    "read",
                    Some(&path),
                ));
            }
            // Fast single-open stack-buffer path for small files (< 8 KiB): zero heap `Vec<u8>`
            // malloc/free, seamlessly continuing on the same fd if >= 8 KiB!
            #[cfg(unix)]
            let bytes = {
                let mut stack_buf = [0u8; 8192];
                match read_file_stack_or_heap(&path, &mut stack_buf)
                    .map_err(|e| throw_errno(vm, &e, "open", Some(&path)))?
                {
                    Ok(n) => {
                        let slice = &stack_buf[..n];
                        if ibex_vm::string::is_all_ascii(slice) {
                            return vm
                                .alloc_ascii_fast(slice)
                                .map(Value::from_string)
                                .map_err(|_| throw_io(vm, "Out of memory allocating string"));
                        }
                        let s = String::from_utf8_lossy(slice);
                        return alloc_str_val(vm, &s);
                    }
                    Err(v) => v,
                }
            };
            #[cfg(not(unix))]
            let bytes =
                read_file_fast(&path).map_err(|e| throw_errno(vm, &e, "open", Some(&path)))?;
            if ibex_vm::string::is_all_ascii(&bytes) {
                return vm
                    .alloc_ascii_owned(bytes)
                    .map(Value::from_string)
                    .map_err(|_| throw_io(vm, "Out of memory allocating string"));
            }
            match String::from_utf8(bytes) {
                Ok(s) => alloc_str_val(vm, &s),
                Err(e) => {
                    let s = String::from_utf8_lossy(e.as_bytes());
                    alloc_str_val(vm, &s)
                }
            }
        }
        OP_FS_WRITE_FILE => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let data_val = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            // Open with `.truncate(false)` so overwriting a regular file reuses allocated blocks
            // on Linux ext4 (~5-6x faster on large files, matching Bun), while guarding non-regular
            // files (FIFOs, `/dev/null`, sockets) via `f.metadata()` and truncating cleanly on
            // partial write errors so stale trailing bytes are never left behind.
            let res = with_bytes(vm, data_val, |bytes| -> Result<(), (&'static str, io::Error)> {
                let mut f = OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(&path)
                    .map_err(|e| ("open", e))?;
                let meta = f.metadata().ok();
                let is_reg = meta.as_ref().is_some_and(|m| m.is_file());
                let old_len = meta.as_ref().map_or(0, |m| m.len());
                let mut written = 0usize;
                while written < bytes.len() {
                    match f.write(&bytes[written..]) {
                        Ok(0) => {
                            if is_reg {
                                let _ = f.set_len(written as u64);
                            }
                            return Err((
                                "write",
                                io::Error::new(
                                    io::ErrorKind::WriteZero,
                                    "failed to write whole buffer",
                                ),
                            ));
                        }
                        Ok(n) => written += n,
                        Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(e) => {
                            if is_reg {
                                let _ = f.set_len(written as u64);
                            }
                            return Err(("write", e));
                        }
                    }
                }
                if is_reg && old_len > bytes.len() as u64 {
                    f.set_len(bytes.len() as u64)
                        .map_err(|e| ("ftruncate", e))?;
                }
                Ok(())
            })?;
            res.map_err(|(sys, e)| throw_errno(vm, &e, sys, Some(&path)))?;
            Ok(Value::UNDEFINED)
        }
        OP_FS_APPEND_FILE => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let data_val = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let res = with_bytes(vm, data_val, |bytes| -> Result<(), (&'static str, io::Error)> {
                let mut f = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .map_err(|e| ("open", e))?;
                f.write_all(bytes).map_err(|e| ("write", e))
            })?;
            res.map_err(|(sys, e)| throw_errno(vm, &e, sys, Some(&path)))?;
            Ok(Value::UNDEFINED)
        }
        OP_FS_EXISTS => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            if EMBEDDED_VFS.with(|v| v.borrow().exists(&path)) {
                return Ok(Value::TRUE);
            }
            Ok(Value::from_bool(Path::new(&path).exists()))
        }
        OP_FS_STAT => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let lstat = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
            if let Some((size, is_dir)) = EMBEDDED_VFS.with(|v| v.borrow().stat(&path)) {
                let obj = alloc_object_with_proto(vm, vm.roots.intrinsics.object_proto, 8)
                    .map_err(|_| throw_io(vm, "OOM"))?;
                let r_o = vm.push_root(Value::from_object(obj));
                let set_res = (|| -> Result<(), Value> {
                    set_prop(vm, r_o, "size", Value::from_f64(size as f64))?;
                    set_prop(
                        vm,
                        r_o,
                        "mode",
                        Value::from_f64(if is_dir {
                            0o40555 as f64
                        } else {
                            0o100444 as f64
                        }),
                    )?;
                    set_prop(vm, r_o, "mtimeMs", Value::from_f64(0.0))?;
                    set_prop(vm, r_o, "isFile", Value::from_bool(!is_dir))?;
                    set_prop(vm, r_o, "isDirectory", Value::from_bool(is_dir))?;
                    set_prop(vm, r_o, "isSymlink", Value::FALSE)
                })();
                let out = vm.root_at(r_o);
                vm.pop_roots(r_o);
                set_res?;
                return Ok(out);
            }
            let meta = if lstat {
                fs::symlink_metadata(&path)
            } else {
                fs::metadata(&path)
            }
            .map_err(|e| throw_errno(vm, &e, if lstat { "lstat" } else { "stat" }, Some(&path)))?;
            let mtime_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs_f64() * 1000.0)
                .unwrap_or(0.0);
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::MetadataExt;
                meta.mode() as f64
            };
            #[cfg(not(unix))]
            let mode = if meta.is_dir() {
                0o40755 as f64
            } else {
                0o100644 as f64
            };

            let obj = alloc_object_with_proto(vm, vm.roots.intrinsics.object_proto, 8)
                .map_err(|_| throw_io(vm, "OOM"))?;
            let r_o = vm.push_root(Value::from_object(obj));
            let set_res = (|| -> Result<(), Value> {
                set_prop(vm, r_o, "size", Value::from_f64(meta.len() as f64))?;
                set_prop(vm, r_o, "mode", Value::from_f64(mode))?;
                set_prop(vm, r_o, "mtimeMs", Value::from_f64(mtime_ms))?;
                set_prop(vm, r_o, "isFile", Value::from_bool(meta.is_file()))?;
                set_prop(vm, r_o, "isDirectory", Value::from_bool(meta.is_dir()))?;
                set_prop(
                    vm,
                    r_o,
                    "isSymlink",
                    Value::from_bool(meta.file_type().is_symlink()),
                )
            })();
            let out = vm.root_at(r_o);
            vm.pop_roots(r_o);
            set_res?;
            Ok(out)
        }
        OP_FS_READDIR => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let with_types = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
            let recursive = args.get(2).and_then(|v| v.as_bool()).unwrap_or(false);
            let mut entries: Vec<(String, String, bool, bool, bool)> = Vec::new();
            if let Some(vfs_entries) = EMBEDDED_VFS.with(|v| v.borrow().readdir(&path, recursive)) {
                entries = vfs_entries
                    .into_iter()
                    .map(|(n, p, f, d)| (n, p, f, d, false))
                    .collect();
            } else if EMBEDDED_VFS.with(|v| matches!(v.borrow().stat(&path), Some((_, false)))) {
                return Err(throw_errno(
                    vm,
                    &io::Error::from_raw_os_error(libc::ENOTDIR),
                    "scandir",
                    Some(&path),
                ));
            } else {
                let root = Path::new(&path);
                collect_readdir(root, root, recursive, &mut entries)
                    .map_err(|e| throw_errno(vm, &e, "scandir", Some(&path)))?;
            }
            if !with_types {
                let names: Vec<String> = entries.into_iter().map(|e| e.0).collect();
                return alloc_str_array(vm, &names);
            }
            let a_name = vm.roots.atoms.intern("name");
            let a_parent = vm.roots.atoms.intern("parentPath");
            let a_path = vm.roots.atoms.intern("path");
            let a_is_f = vm.roots.atoms.intern("_f");
            let a_is_d = vm.roots.atoms.intern("_d");
            let a_is_s = vm.roots.atoms.intern("_s");
            let proto = args
                .get(3)
                .copied()
                .filter(|v| v.is_object())
                .and_then(|v| v.as_ptr())
                .unwrap_or(vm.roots.intrinsics.object_proto);
            // Pre-build one canonical 6-field Dirent shape so all entries allocate via
            // `alloc_object_with_shape_slots` without walking 6 shape transitions per entry.
            let mut sh = root_shape_for_proto(vm, proto);
            let mut dirent_shape = Some(sh);
            for &atom in &[a_name, a_parent, a_path, a_is_f, a_is_d, a_is_s] {
                if let Some((next_sh, _)) = vm.shapes.transition_add(sh, atom, PROP_DEFAULT)
                    && !vm.shapes.is_dict(next_sh)
                {
                    sh = next_sh;
                    dirent_shape = Some(sh);
                } else {
                    dirent_shape = None;
                    break;
                }
            }
            let r_proto = vm.push_root(Value::from_object(proto));
            let arr = alloc_array(vm, entries.len(), ElementsKind::PackedValues).map_err(|_| {
                vm.pop_roots(r_proto);
                throw_io(vm, "OOM")
            })?;
            let r_arr = vm.push_root(Value::from_object(arr));
            let r_par = vm.push_root(Value::UNDEFINED);
            let mut last_par_str = String::new();
            let mut has_par = false;
            for (name, parent, is_f, is_d, is_s) in entries {
                if !has_par || parent != last_par_str {
                    let vp = if ibex_vm::string::is_all_ascii(parent.as_bytes()) {
                        vm.alloc_ascii_fast(parent.as_bytes())
                            .map(Value::from_string)
                            .map_err(|_| throw_io(vm, "OOM"))
                    } else {
                        alloc_str_val(vm, &parent)
                    }
                    .inspect_err(|_| vm.pop_roots(r_proto))?;
                    vm.set_root(r_par, vp);
                    last_par_str = parent;
                    has_par = true;
                }
                let v_name = if ibex_vm::string::is_all_ascii(name.as_bytes()) {
                    vm.alloc_ascii_fast(name.as_bytes())
                        .map(Value::from_string)
                        .map_err(|_| throw_io(vm, "OOM"))
                } else {
                    alloc_str_val(vm, &name)
                }
                .inspect_err(|_| vm.pop_roots(r_proto))?;
                let o_val = if let Some(d_sh) = dirent_shape {
                    let p_cur = vm.root_at(r_proto).as_ptr().unwrap();
                    let v_par = vm.root_at(r_par);
                    let vals = [
                        v_name,
                        v_par,
                        v_par,
                        Value::from_bool(is_f),
                        Value::from_bool(is_d),
                        Value::from_bool(is_s),
                    ];
                    let obj = alloc_object_with_shape_slots(vm, p_cur, d_sh, 6, &vals).map_err(|_| {
                        vm.pop_roots(r_proto);
                        throw_io(vm, "OOM")
                    })?;
                    Value::from_object(obj)
                } else {
                    let r_vn = vm.push_root(v_name);
                    let p_cur = vm.root_at(r_proto).as_ptr().unwrap();
                    let obj = alloc_object_with_proto(vm, p_cur, 6).map_err(|_| {
                        vm.pop_roots(r_proto);
                        throw_io(vm, "OOM")
                    })?;
                    let r_o = vm.push_root(Value::from_object(obj));
                    let vn_live = vm.root_at(r_vn);
                    let o_ptr = vm.root_at(r_o).as_ptr().unwrap();
                    put_own_prop_unchecked(vm, o_ptr, a_name, vn_live).map_err(|_| {
                        vm.pop_roots(r_proto);
                        throw_io(vm, "OOM")
                    })?;
                    let v_par = vm.root_at(r_par);
                    let o_ptr = vm.root_at(r_o).as_ptr().unwrap();
                    put_own_prop_unchecked(vm, o_ptr, a_parent, v_par).map_err(|_| {
                        vm.pop_roots(r_proto);
                        throw_io(vm, "OOM")
                    })?;
                    let v_par = vm.root_at(r_par);
                    let o_ptr = vm.root_at(r_o).as_ptr().unwrap();
                    put_own_prop_unchecked(vm, o_ptr, a_path, v_par).map_err(|_| {
                        vm.pop_roots(r_proto);
                        throw_io(vm, "OOM")
                    })?;
                    let o_ptr = vm.root_at(r_o).as_ptr().unwrap();
                    put_own_prop_unchecked(vm, o_ptr, a_is_f, Value::from_bool(is_f)).map_err(|_| {
                        vm.pop_roots(r_proto);
                        throw_io(vm, "OOM")
                    })?;
                    let o_ptr = vm.root_at(r_o).as_ptr().unwrap();
                    put_own_prop_unchecked(vm, o_ptr, a_is_d, Value::from_bool(is_d)).map_err(|_| {
                        vm.pop_roots(r_proto);
                        throw_io(vm, "OOM")
                    })?;
                    let o_ptr = vm.root_at(r_o).as_ptr().unwrap();
                    put_own_prop_unchecked(vm, o_ptr, a_is_s, Value::from_bool(is_s)).map_err(|_| {
                        vm.pop_roots(r_proto);
                        throw_io(vm, "OOM")
                    })?;
                    let v = vm.root_at(r_o);
                    vm.pop_roots(r_vn);
                    v
                };
                let arr_ptr = vm.root_at(r_arr).as_ptr().unwrap();
                array_push(vm, arr_ptr, o_val).map_err(|_| {
                    vm.pop_roots(r_proto);
                    throw_io(vm, "OOM")
                })?;
            }
            let out = vm.root_at(r_arr);
            vm.pop_roots(r_proto);
            Ok(out)
        }
        OP_FS_MKDIR => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let recursive = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
            let res = if recursive {
                fs::create_dir_all(&path)
            } else {
                fs::create_dir(&path)
            };
            res.map_err(|e| throw_errno(vm, &e, "mkdir", Some(&path)))?;
            Ok(Value::UNDEFINED)
        }
        OP_FS_MKDTEMP => {
            let prefix = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let pid = std::process::id();
            for _ in 0..64 {
                let seq = MKDTEMP_SEQ.fetch_add(1, Ordering::Relaxed);
                let mut rnd_val = 0u64;
                #[cfg(unix)]
                {
                    if let Ok(mut f) = File::open("/dev/urandom") {
                        let mut b = [0u8; 8];
                        if f.read_exact(&mut b).is_ok() {
                            rnd_val = u64::from_le_bytes(b);
                        }
                    }
                }
                if rnd_val == 0 {
                    let ts = std::time::SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_nanos() as u64)
                        .unwrap_or(0);
                    rnd_val = ts ^ ((pid as u64).wrapping_mul(2654435761)) ^ seq;
                }
                let cand = format!("{prefix}{:06x}", (rnd_val ^ seq) & 0xffffff);
                let mut db = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    db.mode(0o700);
                }
                match db.create(&cand) {
                    Ok(()) => return alloc_str_val(vm, &cand),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(throw_errno(vm, &e, "mkdtemp", Some(&cand))),
                }
            }
            Err(throw_io(vm, "mkdtemp: failed to create unique directory"))
        }
        OP_FS_RM => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let recursive = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
            let force = args.get(2).and_then(|v| v.as_bool()).unwrap_or(false);
            let p = Path::new(&path);
            let res = match fs::symlink_metadata(p) {
                Ok(meta) if meta.file_type().is_symlink() => fs::remove_file(p),
                Ok(meta) if meta.is_dir() && recursive => fs::remove_dir_all(p),
                Ok(meta) if meta.is_dir() => fs::remove_dir(p),
                Ok(_) => fs::remove_file(p),
                Err(e) => Err(e),
            };
            match res {
                Ok(()) => Ok(Value::UNDEFINED),
                Err(e) if force && e.kind() == io::ErrorKind::NotFound => Ok(Value::UNDEFINED),
                Err(e) => Err(throw_errno(vm, &e, "rm", Some(&path))),
            }
        }
        OP_FS_REALPATH => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            if let Some(norm) = crate::vfs::EmbeddedVfs::normalize_lookup_path(&path)
                && EMBEDDED_VFS.with(|v| v.borrow().exists(&norm))
            {
                return alloc_str_val(vm, &norm);
            }
            let canon = fs::canonicalize(&path)
                .map_err(|e| throw_errno(vm, &e, "realpath", Some(&path)))?;
            alloc_str_val(vm, &canon.to_string_lossy())
        }
        OP_FS_RENAME => {
            let old_p = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let new_p = to_string_val(vm, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
            fs::rename(&old_p, &new_p).map_err(|e| throw_errno(vm, &e, "rename", Some(&old_p)))?;
            Ok(Value::UNDEFINED)
        }
        OP_FS_COPY_FILE => {
            let src = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let dst = to_string_val(vm, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
            fs::copy(&src, &dst).map_err(|e| throw_errno(vm, &e, "copyfile", Some(&src)))?;
            Ok(Value::UNDEFINED)
        }
        OP_FS_ACCESS => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            if EMBEDDED_VFS.with(|v| v.borrow().exists(&path)) {
                return Ok(Value::UNDEFINED);
            }
            fs::metadata(&path).map_err(|e| throw_errno(vm, &e, "access", Some(&path)))?;
            Ok(Value::UNDEFINED)
        }
        OP_FS_CHMOD => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let mode = args.get(1).and_then(|v| v.as_f64()).unwrap_or(0o644 as f64) as u32;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(mode))
                    .map_err(|e| throw_errno(vm, &e, "chmod", Some(&path)))?;
            }
            #[cfg(not(unix))]
            let _ = (path, mode);
            Ok(Value::UNDEFINED)
        }
        OP_FS_SYMLINK => {
            let target = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let link = to_string_val(vm, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(&target, &link)
                    .map_err(|e| throw_errno(vm, &e, "symlink", Some(&link)))?;
            }
            #[cfg(not(unix))]
            return Err(throw_io(vm, "symlink not supported on this platform"));
            Ok(Value::UNDEFINED)
        }
        OP_FS_READLINK => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let target =
                fs::read_link(&path).map_err(|e| throw_errno(vm, &e, "readlink", Some(&path)))?;
            alloc_str_val(vm, &target.to_string_lossy())
        }
        OP_FS_OPEN => {
            let path = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let flags = args
                .get(1)
                .copied()
                .map(|v| to_string_val(vm, v))
                .transpose()?
                .unwrap_or_else(|| "r".to_string());
            let mut opts = OpenOptions::new();
            match flags.as_str() {
                "r" | "rs" | "sr" => {
                    opts.read(true);
                }
                "r+" | "rs+" | "sr+" => {
                    opts.read(true).write(true);
                }
                "w" => {
                    opts.write(true).create(true).truncate(true);
                }
                "wx" | "xw" => {
                    opts.write(true).create_new(true);
                }
                "w+" => {
                    opts.read(true).write(true).create(true).truncate(true);
                }
                "wx+" | "xw+" => {
                    opts.read(true).write(true).create_new(true);
                }
                "a" => {
                    opts.append(true).create(true);
                }
                "ax" | "xa" => {
                    opts.append(true).create_new(true);
                }
                "a+" => {
                    opts.read(true).append(true).create(true);
                }
                _ => {
                    opts.read(true);
                }
            }
            let file = opts
                .open(&path)
                .map_err(|e| throw_errno(vm, &e, "open", Some(&path)))?;
            let fd = FD_TABLE.with(|t| {
                let mut t = t.borrow_mut();
                let id = t.0;
                t.0 += 1;
                t.1.insert(id, file);
                id
            });
            Ok(Value::from_f64(fd as f64))
        }
        OP_FS_READ_FD => {
            const MAX_READ_FD_BYTES: f64 = 64.0 * 1024.0 * 1024.0;
            let fd = args.first().and_then(|v| v.as_f64()).unwrap_or(-1.0) as i32;
            let raw_max_len = args.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0);
            if !raw_max_len.is_finite() || !(0.0..=MAX_READ_FD_BYTES).contains(&raw_max_len) {
                return Err(throw_io(
                    vm,
                    "fs.readSync: length out of range (0..=64 MiB)",
                ));
            }
            let max_len = raw_max_len as usize;
            let pos = match args.get(2).and_then(|v| v.as_f64()) {
                Some(n) if !n.is_finite() || n < 0.0 => {
                    return Err(throw_io(vm, "fs.readSync: negative or non-finite position"));
                }
                Some(n) => Some(n as u64),
                None => None,
            };
            let res: io::Result<Vec<u8>> = FD_TABLE.with(|t| {
                let mut t = t.borrow_mut();
                let f =
                    t.1.get_mut(&fd)
                        .ok_or_else(|| io::Error::from_raw_os_error(libc::EBADF))?;
                if let Some(off) = pos {
                    f.seek(SeekFrom::Start(off))?;
                }
                let mut buf = vec![0u8; max_len];
                let n = f.read(&mut buf)?;
                buf.truncate(n);
                Ok(buf)
            });
            let bytes = res.map_err(|e| throw_errno(vm, &e, "read", None))?;
            alloc_u8_array(vm, bytes)
        }
        OP_FS_WRITE_FD => {
            let fd = args.first().and_then(|v| v.as_f64()).unwrap_or(-1.0) as i32;
            let data_val = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let pos = match args.get(2).and_then(|v| v.as_f64()) {
                Some(n) if !n.is_finite() || n < 0.0 => {
                    return Err(throw_io(
                        vm,
                        "fs.writeSync: negative or non-finite position",
                    ));
                }
                Some(n) => Some(n as u64),
                None => None,
            };
            let res: io::Result<usize> = with_bytes(vm, data_val, |bytes| {
                FD_TABLE.with(|t| {
                    let mut t = t.borrow_mut();
                    let f = t
                        .1
                        .get_mut(&fd)
                        .ok_or_else(|| io::Error::from_raw_os_error(libc::EBADF))?;
                    if let Some(off) = pos {
                        f.seek(SeekFrom::Start(off))?;
                    }
                    f.write(bytes)
                })
            })?;
            let written = res.map_err(|e| throw_errno(vm, &e, "write", None))?;
            Ok(Value::from_f64(written as f64))
        }
        OP_FS_CLOSE_FD => {
            let fd = args.first().and_then(|v| v.as_f64()).unwrap_or(-1.0) as i32;
            let removed = FD_TABLE.with(|t| t.borrow_mut().1.remove(&fd));
            if removed.is_none() {
                return Err(throw_errno(
                    vm,
                    &io::Error::from_raw_os_error(libc::EBADF),
                    "close",
                    None,
                ));
            }
            Ok(Value::UNDEFINED)
        }
        OP_FS_FSTAT => {
            let fd = args.first().and_then(|v| v.as_f64()).unwrap_or(-1.0) as i32;
            let meta = FD_TABLE
                .with(|t| {
                    let t = t.borrow();
                    let f =
                        t.1.get(&fd)
                            .ok_or_else(|| io::Error::from_raw_os_error(libc::EBADF))?;
                    f.metadata()
                })
                .map_err(|e| throw_errno(vm, &e, "fstat", None))?;
            let mtime_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs_f64() * 1000.0)
                .unwrap_or(0.0);
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::MetadataExt;
                meta.mode() as f64
            };
            #[cfg(not(unix))]
            let mode = 0o100644 as f64;
            let obj = alloc_object_with_proto(vm, vm.roots.intrinsics.object_proto, 8)
                .map_err(|_| throw_io(vm, "OOM"))?;
            let r_o = vm.push_root(Value::from_object(obj));
            let set_res = (|| -> Result<(), Value> {
                set_prop(vm, r_o, "size", Value::from_f64(meta.len() as f64))?;
                set_prop(vm, r_o, "mode", Value::from_f64(mode))?;
                set_prop(vm, r_o, "mtimeMs", Value::from_f64(mtime_ms))?;
                set_prop(vm, r_o, "isFile", Value::from_bool(meta.is_file()))?;
                set_prop(vm, r_o, "isDirectory", Value::from_bool(meta.is_dir()))?;
                set_prop(vm, r_o, "isSymlink", Value::FALSE)
            })();
            let out = vm.root_at(r_o);
            vm.pop_roots(r_o);
            set_res?;
            Ok(out)
        }
        _ => Ok(Value::UNDEFINED),
    }
}
