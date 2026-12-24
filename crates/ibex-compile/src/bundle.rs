//! Multi-chunk classic script compilation (`IBXB`) for oversized Metro/RN bundles.
//!
//! Single `.ibc` modules use 16-bit function, atom, and template indices (up to 65,536
//! entries per module). Large React Native / Metro bundles can exceed 65,536 functions in
//! one file. Because Metro emits each module as a standalone top-level `__d(...)` call,
//! splitting at `\n__d(` boundaries produces semantically identical sequential classic
//! script chunks packed in an `IBXB` container:
//!
//!   `b"IBXB"` | `chunk_count: u32 LE` | (`chunk_len: u32 LE` | `chunk_bytes`)*

use crate::{CompileError, CompileOptions, compile_source};

/// 4-byte container magic for multi-chunk `.ibc` bundles.
pub const IBXB_MAGIC: [u8; 4] = *b"IBXB";

/// Default target byte size per Metro chunk when splitting oversized scripts.
pub const DEFAULT_CHUNK_BYTES: usize = 3 * 1024 * 1024;

/// Pack one or more compiled `.ibc` modules into an `IBXB` container.
pub fn encode_ibxb(chunks: &[Vec<u8>]) -> Vec<u8> {
    let total: usize = 8 + chunks.iter().map(|c| 4 + c.len()).sum::<usize>();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&IBXB_MAGIC);
    out.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    for chunk in chunks {
        out.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out
}

/// Find every byte offset inside `source` where a top-level `\n__d(` Metro module starts
/// (pointing at the `_` of `__d(`).
fn find_metro_boundaries(source: &str) -> Vec<usize> {
    let mut offsets = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel) = source[search_from..].find("\n__d(") {
        offsets.push(search_from + rel + 1);
        search_from += rel + 5;
    }
    offsets
}

/// Split a Metro bundle along `\n__d(` boundaries into chunks of roughly `max_chunk_bytes`.
pub fn split_metro_bundle_chunks(source: &str, max_chunk_bytes: usize) -> Option<Vec<&str>> {
    let split_offsets = find_metro_boundaries(source);
    if split_offsets.len() < 2 {
        return None;
    }
    let mut chunks = Vec::new();
    let mut chunk_start = 0usize;
    let mut last_boundary = 0usize;
    for off in split_offsets {
        if off - chunk_start > max_chunk_bytes && last_boundary > chunk_start {
            chunks.push(&source[chunk_start..last_boundary]);
            chunk_start = last_boundary;
        }
        last_boundary = off;
    }
    if chunk_start < source.len() {
        chunks.push(&source[chunk_start..]);
    }
    if chunks.len() > 1 { Some(chunks) } else { None }
}

/// Split `part` roughly in half at a `\n__d(` boundary for adaptive retry when a single
/// chunk still exceeds the 65,536 per-module pool limit.
fn bisect_metro_chunk(part: &str) -> Option<(&str, &str)> {
    let offsets = find_metro_boundaries(part);
    if offsets.is_empty() {
        return None;
    }
    let mid = offsets[offsets.len() / 2];
    if mid == 0 || mid >= part.len() {
        return None;
    }
    Some((&part[..mid], &part[mid..]))
}

fn is_pool_overflow_error(err: &CompileError) -> bool {
    err.message.contains("more than 65536") || err.message.contains("exceeding max_functions limit")
}

fn compile_chunk_recursive(
    part: &str,
    base_options: &CompileOptions,
    chunk_index: &mut usize,
    out: &mut Vec<Vec<u8>>,
) -> Result<(), CompileError> {
    let mut opts = base_options.clone();
    if !base_options.filename.is_empty() {
        opts.filename = format!("{}#chunk{}", base_options.filename, *chunk_index);
    }
    match compile_source(part, &opts) {
        Ok(ibc) => {
            *chunk_index += 1;
            out.push(ibc);
            Ok(())
        }
        Err(err) if is_pool_overflow_error(&err) => {
            if let Some((left, right)) = bisect_metro_chunk(part) {
                compile_chunk_recursive(left, base_options, chunk_index, out)?;
                compile_chunk_recursive(right, base_options, chunk_index, out)?;
                Ok(())
            } else {
                Err(err)
            }
        }
        Err(err) => Err(err),
    }
}

/// Compile classic script source into one or more `.ibc` modules, splitting along Metro
/// `\n__d(` boundaries if a single module exceeds the 65,536 pool limit.
pub fn compile_script_chunks(
    source: &str,
    options: &CompileOptions,
) -> Result<Vec<Vec<u8>>, CompileError> {
    match compile_source(source, options) {
        Ok(ibc) => Ok(vec![ibc]),
        Err(err) if options.is_script && is_pool_overflow_error(&err) => {
            let parts = split_metro_bundle_chunks(source, DEFAULT_CHUNK_BYTES)
                .or_else(|| bisect_metro_chunk(source).map(|(l, r)| vec![l, r]));
            let Some(parts) = parts else {
                return Err(err);
            };
            let mut out = Vec::with_capacity(parts.len());
            let mut chunk_index = 0usize;
            for part in parts {
                compile_chunk_recursive(part, options, &mut chunk_index, &mut out)?;
            }
            Ok(out)
        }
        Err(err) => Err(err),
    }
}

/// Compile classic script source into either a single `.ibc` module or an `IBXB` multi-chunk
/// container when the script exceeds the 65,536 per-module pool limit.
pub fn compile_script_bundle(
    source: &str,
    options: &CompileOptions,
) -> Result<Vec<u8>, CompileError> {
    let chunks = compile_script_chunks(source, options)?;
    if chunks.len() == 1 {
        Ok(chunks.into_iter().next().unwrap())
    } else {
        Ok(encode_ibxb(&chunks))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_encode_ibxb_roundtrip() {
        let src = "var __r = 0;\n__d(function(){return 1;},0,[]);\n__d(function(){return 2;},1,[]);\n__d(function(){return 3;},2,[]);\n__r(0);\n";
        let parts = split_metro_bundle_chunks(src, 40).expect("should split");
        assert!(parts.len() >= 2);
        assert_eq!(parts.concat(), src);

        let opts = CompileOptions::classic_script();
        let compiled: Vec<Vec<u8>> = parts
            .iter()
            .map(|p| compile_source(p, &opts).unwrap())
            .collect();
        let blob = encode_ibxb(&compiled);
        assert_eq!(&blob[..4], &IBXB_MAGIC);
        let count = u32::from_le_bytes(blob[4..8].try_into().unwrap()) as usize;
        assert_eq!(count, compiled.len());
        let mut off = 8usize;
        for chunk in &compiled {
            let len = u32::from_le_bytes(blob[off..off + 4].try_into().unwrap()) as usize;
            off += 4;
            assert_eq!(&blob[off..off + len], chunk.as_slice());
            off += len;
        }
        assert_eq!(off, blob.len());
    }
}
