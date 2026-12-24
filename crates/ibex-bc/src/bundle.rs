//! Multi-chunk `.ibc` bytecode bundle container (`IBXB` v1).
//!
//! Single `.ibc` (`IBC0`) modules use 16-bit function, atom, and template indices (up to
//! 65,536 entries per module). Oversized classic script bundles (for example large React
//! Native / Metro bundles) are packed as sequential `.ibc` chunks inside an `IBXB` container:
//!
//!   `b"IBXB"` | `version: u32 LE (= 1)` | `chunk_count: u32 LE (>= 1)`
//!   followed by `chunk_count` entries of (`chunk_len: u32 LE` | `chunk_bytes`).
//!
//! @ref LLP 0001#34-bytecode-isa-and-musttail-dispatch -- IBXB v1 multi-chunk container codec

use crate::verify::VerifyError;

/// 4-byte container magic for multi-chunk `.ibc` bundles.
pub const IBXB_MAGIC: [u8; 4] = *b"IBXB";

/// Current `IBXB` wire format version.
pub const IBXB_VERSION: u32 = 1;

/// Fixed byte length of the `IBXB` container header (`magic` + `version` + `chunk_count`).
pub const IBXB_HEADER_SIZE: usize = 12;

/// Pack one or more compiled `.ibc` modules into an `IBXB` v1 container.
pub fn encode_ibxb<T: AsRef<[u8]>>(chunks: &[T]) -> Result<Vec<u8>, VerifyError> {
    if chunks.is_empty() {
        return Err(VerifyError::new(
            "bundle.empty",
            "IBXB bundle must contain at least one chunk",
        ));
    }
    let chunk_count = u32::try_from(chunks.len()).map_err(|_| {
        VerifyError::new(
            "bundle.count",
            format!("IBXB chunk count {} exceeds u32::MAX", chunks.len()),
        )
    })?;
    let mut total = IBXB_HEADER_SIZE;
    for (idx, chunk) in chunks.iter().enumerate() {
        let len = chunk.as_ref().len();
        if u32::try_from(len).is_err() {
            return Err(VerifyError::new(
                "bundle.chunk_len",
                format!("IBXB chunk {idx} byte length {len} exceeds u32::MAX"),
            ));
        }
        total = total
            .checked_add(4)
            .and_then(|n| n.checked_add(len))
            .ok_or_else(|| VerifyError::new("bundle.size", "IBXB total byte size overflow"))?;
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&IBXB_MAGIC);
    out.extend_from_slice(&IBXB_VERSION.to_le_bytes());
    out.extend_from_slice(&chunk_count.to_le_bytes());
    for chunk in chunks {
        let raw = chunk.as_ref();
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out.extend_from_slice(raw);
    }
    Ok(out)
}

/// Zero-copy, bounds-checked decoder for an `IBXB` v1 container.
///
/// Validates the magic, version, non-zero chunk count, per-chunk byte bounds, and absence of
/// trailing bytes without copying any chunk payload. Callers should verify each returned
/// `.ibc` chunk slice with [`crate::verify_module_header`] before executing.
pub fn decode_ibxb(bytes: &[u8]) -> Result<Vec<&[u8]>, VerifyError> {
    if bytes.len() < IBXB_HEADER_SIZE {
        return Err(VerifyError::new(
            "bundle.truncated",
            format!(
                "IBXB header truncated: expected at least {IBXB_HEADER_SIZE} bytes, got {}",
                bytes.len()
            ),
        ));
    }
    if bytes[..4] != IBXB_MAGIC {
        return Err(VerifyError::new(
            "bundle.magic",
            "invalid IBXB container magic",
        ));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != IBXB_VERSION {
        return Err(VerifyError::new(
            "bundle.version",
            format!("unsupported IBXB version {version} (expected {IBXB_VERSION})"),
        ));
    }
    let chunk_count = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    if chunk_count == 0 {
        return Err(VerifyError::new(
            "bundle.empty",
            "IBXB container declares zero chunks",
        ));
    }
    // Bound pre-allocation by remaining bytes (each chunk needs at least its 4-byte length prefix).
    let max_possible = (bytes.len() - IBXB_HEADER_SIZE) / 4;
    if chunk_count > max_possible {
        return Err(VerifyError::new(
            "bundle.truncated",
            format!(
                "IBXB chunk_count {chunk_count} exceeds maximum possible for {} payload bytes",
                bytes.len() - IBXB_HEADER_SIZE
            ),
        ));
    }
    let mut chunks = Vec::with_capacity(chunk_count);
    let mut off = IBXB_HEADER_SIZE;
    for idx in 0..chunk_count {
        let len_end = off.checked_add(4).ok_or_else(|| {
            VerifyError::new("bundle.truncated", "IBXB chunk length offset overflow")
        })?;
        if len_end > bytes.len() {
            return Err(VerifyError::new(
                "bundle.truncated",
                format!("IBXB truncated before chunk {idx} length"),
            ));
        }
        let len = u32::from_le_bytes([
            bytes[off],
            bytes[off + 1],
            bytes[off + 2],
            bytes[off + 3],
        ]) as usize;
        let chunk_end = len_end.checked_add(len).ok_or_else(|| {
            VerifyError::new("bundle.truncated", "IBXB chunk payload offset overflow")
        })?;
        if chunk_end > bytes.len() {
            return Err(VerifyError::new(
                "bundle.truncated",
                format!(
                    "IBXB chunk {idx} length {len} exceeds remaining {} bytes",
                    bytes.len() - len_end
                ),
            ));
        }
        chunks.push(&bytes[len_end..chunk_end]);
        off = chunk_end;
    }
    if off != bytes.len() {
        return Err(VerifyError::new(
            "bundle.trailing",
            format!("IBXB container has {} trailing bytes", bytes.len() - off),
        ));
    }
    Ok(chunks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_ibxb_roundtrip() {
        let chunks = vec![b"IBC0aaa".to_vec(), b"IBC0bbbbb".to_vec()];
        let blob = encode_ibxb(&chunks).expect("encode");
        assert_eq!(&blob[0..4], &IBXB_MAGIC);
        assert_eq!(u32::from_le_bytes(blob[4..8].try_into().unwrap()), IBXB_VERSION);
        assert_eq!(u32::from_le_bytes(blob[8..12].try_into().unwrap()), 2);

        let decoded = decode_ibxb(&blob).expect("decode");
        assert_eq!(decoded.len(), 2);
        assert_eq!(decoded[0], b"IBC0aaa");
        assert_eq!(decoded[1], b"IBC0bbbbb");
    }

    #[test]
    fn ibxb_rejects_malformed_inputs() {
        assert_eq!(encode_ibxb::<&[u8]>(&[]).unwrap_err().kind, "bundle.empty");

        // Truncated header
        assert_eq!(decode_ibxb(b"IBXB\x01\x00").unwrap_err().kind, "bundle.truncated");

        // Wrong magic
        let mut bad_magic = encode_ibxb(&[b"IBC0"]).unwrap();
        bad_magic[0] = b'X';
        assert_eq!(decode_ibxb(&bad_magic).unwrap_err().kind, "bundle.magic");

        // Unsupported version
        let mut bad_ver = encode_ibxb(&[b"IBC0"]).unwrap();
        bad_ver[4..8].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(decode_ibxb(&bad_ver).unwrap_err().kind, "bundle.version");

        // Zero chunks
        let mut zero_chunks = Vec::new();
        zero_chunks.extend_from_slice(&IBXB_MAGIC);
        zero_chunks.extend_from_slice(&IBXB_VERSION.to_le_bytes());
        zero_chunks.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(decode_ibxb(&zero_chunks).unwrap_err().kind, "bundle.empty");

        // Adversarial huge chunk_count must fail fast without OOM
        let mut huge_count = Vec::new();
        huge_count.extend_from_slice(&IBXB_MAGIC);
        huge_count.extend_from_slice(&IBXB_VERSION.to_le_bytes());
        huge_count.extend_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decode_ibxb(&huge_count).unwrap_err().kind, "bundle.truncated");

        // Truncated chunk payload and overflowing chunk_len
        let valid = encode_ibxb(&[b"IBC0payload"]).unwrap();
        assert_eq!(decode_ibxb(&valid[..valid.len() - 1]).unwrap_err().kind, "bundle.truncated");

        let mut huge_len = valid.clone();
        huge_len[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decode_ibxb(&huge_len).unwrap_err().kind, "bundle.truncated");

        // Trailing garbage bytes
        let mut trailing = valid;
        trailing.push(0);
        assert_eq!(decode_ibxb(&trailing).unwrap_err().kind, "bundle.trailing");
    }
}
