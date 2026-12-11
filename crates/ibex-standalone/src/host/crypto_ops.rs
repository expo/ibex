//! Feature-gated pure-Rust `node:crypto` host ops (`LLP 0019`, `LLP 0031` Slice 1A).
//!
//! Reuses `sha1`, `sha2`, `hmac`, `pbkdf2`, `hkdf`, and `subtle` already in `Cargo.lock`
//! alongside `ibex-web-core`'s `subtle-crypto` tier. Uses zero-copy `with_bytes` /
//! `try_borrow_raw_bytes` views and incremental Rust `Hash`/`Hmac` handles so streaming
//! `.update(chunk)` never copies or `Buffer.concat`s chunks in JS.

use super::{alloc_str_val, alloc_u8_array, throw_io, try_borrow_raw_bytes, with_bytes};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use ibex_value::Value;
use ibex_vm::Vm;
use ibex_vm::coerce::to_string_val;
use pbkdf2::pbkdf2_hmac;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use subtle::ConstantTimeEq;

pub const OP_CRYPTO_RANDOM_BYTES: u16 = 60;
pub const OP_CRYPTO_RANDOM_UUID: u16 = 61;
pub const OP_CRYPTO_TIMING_SAFE_EQ: u16 = 62;
pub const OP_CRYPTO_HASH: u16 = 63;
pub const OP_CRYPTO_HMAC: u16 = 64;
pub const OP_CRYPTO_PBKDF2: u16 = 65;
pub const OP_CRYPTO_HKDF: u16 = 66;
pub const OP_CRYPTO_HASH_INIT: u16 = 120;
pub const OP_CRYPTO_HASH_UPDATE: u16 = 121;
pub const OP_CRYPTO_HASH_DIGEST: u16 = 122;
pub const OP_CRYPTO_HMAC_INIT: u16 = 123;
pub const OP_CRYPTO_HMAC_UPDATE: u16 = 124;
pub const OP_CRYPTO_HMAC_DIGEST: u16 = 125;

enum StreamingHash {
    Sha1(Sha1),
    Sha256(Sha256),
    Sha384(Sha384),
    Sha512(Sha512),
}

impl StreamingHash {
    fn new(alg: &str) -> Result<Self, String> {
        match alg {
            "sha1" | "sha-1" => Ok(Self::Sha1(Sha1::new())),
            "sha256" | "sha-256" => Ok(Self::Sha256(Sha256::new())),
            "sha384" | "sha-384" => Ok(Self::Sha384(Sha384::new())),
            "sha512" | "sha-512" => Ok(Self::Sha512(Sha512::new())),
            other => Err(format!("unsupported hash algorithm: {other}")),
        }
    }
    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Sha1(h) => h.update(data),
            Self::Sha256(h) => h.update(data),
            Self::Sha384(h) => h.update(data),
            Self::Sha512(h) => h.update(data),
        }
    }
    fn finalize(self) -> Vec<u8> {
        match self {
            Self::Sha1(h) => h.finalize().to_vec(),
            Self::Sha256(h) => h.finalize().to_vec(),
            Self::Sha384(h) => h.finalize().to_vec(),
            Self::Sha512(h) => h.finalize().to_vec(),
        }
    }
}

enum StreamingHmac {
    Sha1(Hmac<Sha1>),
    Sha256(Hmac<Sha256>),
    Sha384(Hmac<Sha384>),
    Sha512(Hmac<Sha512>),
}

impl StreamingHmac {
    fn new(alg: &str, key: &[u8]) -> Result<Self, String> {
        match alg {
            "sha1" | "sha-1" => Hmac::<Sha1>::new_from_slice(key)
                .map(Self::Sha1)
                .map_err(|e| format!("hmac: {e}")),
            "sha256" | "sha-256" => Hmac::<Sha256>::new_from_slice(key)
                .map(Self::Sha256)
                .map_err(|e| format!("hmac: {e}")),
            "sha384" | "sha-384" => Hmac::<Sha384>::new_from_slice(key)
                .map(Self::Sha384)
                .map_err(|e| format!("hmac: {e}")),
            "sha512" | "sha-512" => Hmac::<Sha512>::new_from_slice(key)
                .map(Self::Sha512)
                .map_err(|e| format!("hmac: {e}")),
            other => Err(format!("unsupported hmac algorithm: {other}")),
        }
    }
    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Sha1(m) => m.update(data),
            Self::Sha256(m) => m.update(data),
            Self::Sha384(m) => m.update(data),
            Self::Sha512(m) => m.update(data),
        }
    }
    fn finalize(self) -> Vec<u8> {
        match self {
            Self::Sha1(m) => m.finalize().into_bytes().to_vec(),
            Self::Sha256(m) => m.finalize().into_bytes().to_vec(),
            Self::Sha384(m) => m.finalize().into_bytes().to_vec(),
            Self::Sha512(m) => m.finalize().into_bytes().to_vec(),
        }
    }
}

thread_local! {
    static HASH_HANDLES: RefCell<HashMap<u64, StreamingHash>> = RefCell::new(HashMap::new());
    static HMAC_HANDLES: RefCell<HashMap<u64, StreamingHmac>> = RefCell::new(HashMap::new());
    static NEXT_CRYPTO_ID: Cell<u64> = const { Cell::new(1) };
}

pub fn reset_crypto_handles() {
    HASH_HANDLES.with(|m| m.borrow_mut().clear());
    HMAC_HANDLES.with(|m| m.borrow_mut().clear());
    // Do NOT reset NEXT_CRYPTO_ID back to 1 so stale handles from an earlier VM on the same
    // thread can never alias a freshly created handle in a newer VM.
}

fn next_id() -> u64 {
    NEXT_CRYPTO_ID.with(|n| {
        let cur = n.get();
        // Stay within exact IEEE-754 safe integer range (`< 2^53`).
        let next = if cur >= ((1u64 << 53) - 1) { 1 } else { cur + 1 };
        n.set(next);
        cur
    })
}

fn crypto_id_arg(args: &[Value]) -> Option<u64> {
    let f = args.first().and_then(|v| v.as_f64())?;
    if !f.is_finite() || f < 1.0 || f > ((1u64 << 53) - 1) as f64 {
        return None;
    }
    Some(f as u64)
}

fn fill_os_random(buf: &mut [u8]) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::fs::File;
        use std::io::Read;
        let mut f = File::open("/dev/urandom").map_err(|e| format!("open /dev/urandom: {e}"))?;
        f.read_exact(buf)
            .map_err(|e| format!("read /dev/urandom: {e}"))
    }
    #[cfg(not(unix))]
    {
        let _ = buf;
        Err("OS CSPRNG not implemented for non-unix target yet".to_string())
    }
}

/// Constant-time equality over two equal-length slices using 8-byte word XOR accumulation
/// followed by a single `subtle::ConstantTimeEq` check on the 64-bit accumulator (zero
/// data-dependent branches, ~50× faster than per-byte `black_box` barriers).
fn ct_bytes_eq(a: &[u8], b: &[u8]) -> bool {
    debug_assert_eq!(a.len(), b.len());
    let mut diff: u64 = 0;
    let (a_chunks, a_rem) = a.as_chunks::<8>();
    let (b_chunks, b_rem) = b.as_chunks::<8>();
    for (ca, cb) in a_chunks.iter().zip(b_chunks.iter()) {
        diff |= u64::from_ne_bytes(*ca) ^ u64::from_ne_bytes(*cb);
    }
    for (&ba, &bb) in a_rem.iter().zip(b_rem.iter()) {
        diff |= (ba ^ bb) as u64;
    }
    // Use `subtle` on the final word to preserve compiler optimization barrier.
    bool::from(diff.ct_eq(&0u64))
}

pub fn dispatch_crypto(vm: &mut Vm, args: &[Value], op: u16) -> Result<Value, Value> {
    match op {
        OP_CRYPTO_RANDOM_BYTES => {
            let raw_len = args.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
            if !raw_len.is_finite() || raw_len < 0.0 || raw_len > (64 * 1024 * 1024) as f64 {
                return Err(throw_io(vm, "randomBytes: size out of range (0..=64 MiB)"));
            }
            let len = raw_len as usize;
            let mut buf = vec![0u8; len];
            fill_os_random(&mut buf).map_err(|e| throw_io(vm, &e))?;
            alloc_u8_array(vm, buf)
        }
        OP_CRYPTO_RANDOM_UUID => {
            let mut b = [0u8; 16];
            fill_os_random(&mut b).map_err(|e| throw_io(vm, &e))?;
            b[6] = (b[6] & 0x0f) | 0x40;
            b[8] = (b[8] & 0x3f) | 0x80;
            let uuid = format!(
                "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
            );
            alloc_str_val(vm, &uuid)
        }
        OP_CRYPTO_TIMING_SAFE_EQ => {
            let a_v = args.first().copied().unwrap_or(Value::UNDEFINED);
            let b_v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let fast = match (try_borrow_raw_bytes(vm, a_v), try_borrow_raw_bytes(vm, b_v)) {
                (Ok(Some(a)), Ok(Some(b))) => {
                    if a.len() != b.len() {
                        Some(Err("timingSafeEqual: length mismatch"))
                    } else {
                        Some(Ok(ct_bytes_eq(a, b)))
                    }
                }
                (Err(e), _) | (_, Err(e)) => Some(Err(e)),
                _ => None,
            };
            if let Some(res) = fast {
                return match res {
                    Ok(v) => Ok(Value::from_bool(v)),
                    Err(msg) => Err(throw_io(vm, msg)),
                };
            }
            let mut scope = vm.root_scope();
            let h_b = scope.root(b_v);
            let a = with_bytes(scope.vm(), a_v, |s| s.to_vec())?;
            let b_live = scope.get(h_b);
            let eq = with_bytes(scope.vm(), b_live, |b| {
                if a.len() != b.len() {
                    return Err("timingSafeEqual: length mismatch");
                }
                Ok(ct_bytes_eq(a.as_slice(), b))
            })?;
            match eq {
                Ok(v) => Ok(Value::from_bool(v)),
                Err(msg) => Err(throw_io(scope.vm(), msg)),
            }
        }
        OP_CRYPTO_HASH => {
            let data_v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let mut scope = vm.root_scope();
            let h_data = scope.root(data_v);
            let alg = to_string_val(scope.vm(), args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let alg_lc = alg.to_ascii_lowercase();
            let data_live = scope.get(h_data);
            let digest = with_bytes(scope.vm(), data_live, |data| match alg_lc.as_str() {
                "sha1" | "sha-1" => Ok(Sha1::digest(data).to_vec()),
                "sha256" | "sha-256" => Ok(Sha256::digest(data).to_vec()),
                "sha384" | "sha-384" => Ok(Sha384::digest(data).to_vec()),
                "sha512" | "sha-512" => Ok(Sha512::digest(data).to_vec()),
                other => Err(format!("unsupported hash algorithm: {other}")),
            })?
            .map_err(|e| throw_io(scope.vm(), &e))?;
            alloc_u8_array(scope.vm(), digest)
        }
        OP_CRYPTO_HMAC => {
            let key_v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let data_v = args.get(2).copied().unwrap_or(Value::UNDEFINED);
            let mut scope = vm.root_scope();
            let h_key = scope.root(key_v);
            let h_data = scope.root(data_v);
            let alg = to_string_val(scope.vm(), args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let alg_lc = alg.to_ascii_lowercase();
            let key_live = scope.get(h_key);
            let mut h = with_bytes(scope.vm(), key_live, |key| StreamingHmac::new(&alg_lc, key))?
                .map_err(|e| throw_io(scope.vm(), &e))?;
            let data_live = scope.get(h_data);
            with_bytes(scope.vm(), data_live, |data| h.update(data))?;
            alloc_u8_array(scope.vm(), h.finalize())
        }
        OP_CRYPTO_HASH_INIT => {
            let alg = to_string_val(vm, args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let h = StreamingHash::new(&alg.to_ascii_lowercase()).map_err(|e| throw_io(vm, &e))?;
            let id = next_id();
            HASH_HANDLES.with(|m| m.borrow_mut().insert(id, h));
            Ok(Value::from_f64(id as f64))
        }
        OP_CRYPTO_HASH_UPDATE => {
            let Some(id) = crypto_id_arg(args) else {
                return Err(throw_io(vm, "Digest already called"));
            };
            let data_v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let ok = with_bytes(vm, data_v, |data| {
                HASH_HANDLES.with(|m| {
                    if let Some(h) = m.borrow_mut().get_mut(&id) {
                        h.update(data);
                        true
                    } else {
                        false
                    }
                })
            })?;
            if !ok {
                return Err(throw_io(vm, "Digest already called"));
            }
            Ok(Value::UNDEFINED)
        }
        OP_CRYPTO_HASH_DIGEST => {
            let h = crypto_id_arg(args)
                .and_then(|id| HASH_HANDLES.with(|m| m.borrow_mut().remove(&id)));
            let Some(h) = h else {
                return Err(throw_io(vm, "Digest already called"));
            };
            alloc_u8_array(vm, h.finalize())
        }
        OP_CRYPTO_HMAC_INIT => {
            let key_v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let mut scope = vm.root_scope();
            let h_key = scope.root(key_v);
            let alg = to_string_val(scope.vm(), args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let alg_lc = alg.to_ascii_lowercase();
            let key_live = scope.get(h_key);
            let h = with_bytes(scope.vm(), key_live, |key| StreamingHmac::new(&alg_lc, key))?
                .map_err(|e| throw_io(scope.vm(), &e))?;
            let id = next_id();
            HMAC_HANDLES.with(|m| m.borrow_mut().insert(id, h));
            Ok(Value::from_f64(id as f64))
        }
        OP_CRYPTO_HMAC_UPDATE => {
            let Some(id) = crypto_id_arg(args) else {
                return Err(throw_io(vm, "Digest already called"));
            };
            let data_v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let ok = with_bytes(vm, data_v, |data| {
                HMAC_HANDLES.with(|m| {
                    if let Some(h) = m.borrow_mut().get_mut(&id) {
                        h.update(data);
                        true
                    } else {
                        false
                    }
                })
            })?;
            if !ok {
                return Err(throw_io(vm, "Digest already called"));
            }
            Ok(Value::UNDEFINED)
        }
        OP_CRYPTO_HMAC_DIGEST => {
            let h = crypto_id_arg(args)
                .and_then(|id| HMAC_HANDLES.with(|m| m.borrow_mut().remove(&id)));
            let Some(h) = h else {
                return Err(throw_io(vm, "Digest already called"));
            };
            alloc_u8_array(vm, h.finalize())
        }
        OP_CRYPTO_PBKDF2 => {
            const MAX_PBKDF2_ITERS: f64 = 10_000_000.0;
            const MAX_PBKDF2_KEYLEN: f64 = 1024.0 * 1024.0;
            let pass_v = args.first().copied().unwrap_or(Value::UNDEFINED);
            let salt_v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let raw_iters = args.get(2).and_then(|v| v.as_f64()).unwrap_or(1.0);
            if !raw_iters.is_finite() || !(1.0..=MAX_PBKDF2_ITERS).contains(&raw_iters) {
                return Err(throw_io(
                    vm,
                    "pbkdf2: iterations out of range (1..=10000000)",
                ));
            }
            let raw_keylen = args.get(3).and_then(|v| v.as_f64()).unwrap_or(32.0);
            if !raw_keylen.is_finite() || !(0.0..=MAX_PBKDF2_KEYLEN).contains(&raw_keylen) {
                return Err(throw_io(vm, "pbkdf2: keylen out of range (0..=1 MiB)"));
            }
            let iters = raw_iters as u32;
            let keylen = raw_keylen as usize;
            let mut scope = vm.root_scope();
            let h_pass = scope.root(pass_v);
            let h_salt = scope.root(salt_v);
            let alg = to_string_val(scope.vm(), args.get(4).copied().unwrap_or(Value::UNDEFINED))?;
            let alg_lc = alg.to_ascii_lowercase();
            let pass_live = scope.get(h_pass);
            let salt_live = scope.get(h_salt);
            let mut out = vec![0u8; keylen];
            let fast = match (
                try_borrow_raw_bytes(scope.vm_ref(), pass_live),
                try_borrow_raw_bytes(scope.vm_ref(), salt_live),
            ) {
                (Ok(Some(pass)), Ok(Some(salt))) => {
                    Some(run_pbkdf2(&alg_lc, pass, salt, iters, &mut out))
                }
                (Err(e), _) | (_, Err(e)) => Some(Err(e.to_string())),
                _ => None,
            };
            let res: Result<(), String> = match fast {
                Some(r) => r,
                None => {
                    let pass = with_bytes(scope.vm(), pass_live, |s| s.to_vec())?;
                    let salt_live2 = scope.get(h_salt);
                    with_bytes(scope.vm(), salt_live2, |salt| {
                        run_pbkdf2(&alg_lc, &pass, salt, iters, &mut out)
                    })?
                }
            };
            res.map_err(|e| throw_io(scope.vm(), &e))?;
            alloc_u8_array(scope.vm(), out)
        }
        OP_CRYPTO_HKDF => {
            let ikm_v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let salt_v = args.get(2).copied().unwrap_or(Value::UNDEFINED);
            let info_v = args.get(3).copied().unwrap_or(Value::UNDEFINED);
            let mut scope = vm.root_scope();
            let h_ikm = scope.root(ikm_v);
            let h_salt = scope.root(salt_v);
            let h_info = scope.root(info_v);
            let alg = to_string_val(scope.vm(), args.first().copied().unwrap_or(Value::UNDEFINED))?;
            let alg_lc = alg.to_ascii_lowercase();
            let max_keylen: usize = match alg_lc.as_str() {
                "sha1" | "sha-1" => 255 * 20,
                "sha256" | "sha-256" => 255 * 32,
                "sha384" | "sha-384" => 255 * 48,
                "sha512" | "sha-512" => 255 * 64,
                other => return Err(throw_io(scope.vm(), &format!("unsupported hkdf digest: {other}"))),
            };
            let raw_keylen = args.get(4).and_then(|v| v.as_f64()).unwrap_or(32.0);
            if !raw_keylen.is_finite() || raw_keylen < 0.0 || raw_keylen > max_keylen as f64 {
                return Err(throw_io(scope.vm(), "hkdf: keylen out of RFC 5869 range"));
            }
            let keylen = raw_keylen as usize;
            let ikm_live = scope.get(h_ikm);
            let salt_live = scope.get(h_salt);
            let info_live = scope.get(h_info);
            let mut out = vec![0u8; keylen];
            let fast = match (
                try_borrow_raw_bytes(scope.vm_ref(), ikm_live),
                try_borrow_raw_bytes(scope.vm_ref(), salt_live),
                try_borrow_raw_bytes(scope.vm_ref(), info_live),
            ) {
                (Ok(Some(ikm)), Ok(Some(salt)), Ok(Some(info))) => {
                    Some(Ok(run_hkdf(&alg_lc, ikm, salt, info, &mut out)))
                }
                (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => Some(Err(e)),
                _ => None,
            };
            let ok = match fast {
                Some(Ok(b)) => b,
                Some(Err(e)) => return Err(throw_io(scope.vm(), e)),
                None => {
                    let ikm = with_bytes(scope.vm(), ikm_live, |s| s.to_vec())?;
                    let salt_live2 = scope.get(h_salt);
                    let salt = with_bytes(scope.vm(), salt_live2, |s| s.to_vec())?;
                    let info_live2 = scope.get(h_info);
                    with_bytes(scope.vm(), info_live2, |info| run_hkdf(&alg_lc, &ikm, &salt, info, &mut out))?
                }
            };
            if !ok {
                return Err(throw_io(scope.vm(), "hkdf expand failed"));
            }
            alloc_u8_array(scope.vm(), out)
        }
        _ => Ok(Value::UNDEFINED),
    }
}

fn run_pbkdf2(alg_lc: &str, pass: &[u8], salt: &[u8], iters: u32, out: &mut [u8]) -> Result<(), String> {
    match alg_lc {
        "sha1" | "sha-1" => pbkdf2_hmac::<Sha1>(pass, salt, iters, out),
        "sha256" | "sha-256" => pbkdf2_hmac::<Sha256>(pass, salt, iters, out),
        "sha384" | "sha-384" => pbkdf2_hmac::<Sha384>(pass, salt, iters, out),
        "sha512" | "sha-512" => pbkdf2_hmac::<Sha512>(pass, salt, iters, out),
        other => return Err(format!("unsupported pbkdf2 digest: {other}")),
    }
    Ok(())
}

fn run_hkdf(alg_lc: &str, ikm: &[u8], salt: &[u8], info: &[u8], out: &mut [u8]) -> bool {
    let salt_opt = if salt.is_empty() { None } else { Some(salt) };
    match alg_lc {
        "sha1" | "sha-1" => Hkdf::<Sha1>::new(salt_opt, ikm).expand(info, out).is_ok(),
        "sha256" | "sha-256" => Hkdf::<Sha256>::new(salt_opt, ikm).expand(info, out).is_ok(),
        "sha384" | "sha-384" => Hkdf::<Sha384>::new(salt_opt, ikm).expand(info, out).is_ok(),
        "sha512" | "sha-512" => Hkdf::<Sha512>::new(salt_opt, ikm).expand(info, out).is_ok(),
        _ => false,
    }
}
