//! Feature-gated `node:zlib` host operations over already-linked `flate2` (`LLP 0019`).

use super::{alloc_u8_array, throw_io, with_bytes};
use flate2::Compression;
use flate2::read::{DeflateDecoder, GzDecoder, ZlibDecoder};
use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};
use ibex_value::Value;
use ibex_vm::Vm;
use std::io::{Read, Write};

pub const OP_ZLIB_OP: u16 = 50;
const MAX_ZLIB_DECOMPRESSED_BYTES: usize = 128 * 1024 * 1024;

fn read_decompressed_bounded<R: Read>(reader: R, op_name: &str) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    reader
        .take((MAX_ZLIB_DECOMPRESSED_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("{op_name} failed: {e}"))?;
    if buf.len() > MAX_ZLIB_DECOMPRESSED_BYTES {
        return Err(format!(
            "{op_name} failed: decompressed output exceeded 128 MiB limit"
        ));
    }
    Ok(buf)
}

/// kind: 0=gzip, 1=gunzip, 2=deflate, 3=inflate, 4=deflateRaw, 5=inflateRaw
pub fn dispatch_zlib(vm: &mut Vm, args: &[Value], op: u16) -> Result<Value, Value> {
    if op != OP_ZLIB_OP {
        return Ok(Value::UNDEFINED);
    }
    let kind = args.first().and_then(|v| v.as_f64()).unwrap_or(-1.0) as i32;
    let in_val = args.get(1).copied().unwrap_or(Value::UNDEFINED);

    let out = with_bytes(vm, in_val, |input| -> Result<Vec<u8>, String> {
        match kind {
            0 => {
                let mut enc = GzEncoder::new(Vec::new(), Compression::default());
                enc.write_all(input)
                    .and_then(|()| enc.finish())
                    .map_err(|e| format!("gzip failed: {e}"))
            }
            1 => read_decompressed_bounded(GzDecoder::new(input), "gunzip"),
            2 => {
                let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
                enc.write_all(input)
                    .and_then(|()| enc.finish())
                    .map_err(|e| format!("deflate failed: {e}"))
            }
            3 => read_decompressed_bounded(ZlibDecoder::new(input), "inflate"),
            4 => {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(input)
                    .and_then(|()| enc.finish())
                    .map_err(|e| format!("deflateRaw failed: {e}"))
            }
            5 => read_decompressed_bounded(DeflateDecoder::new(input), "inflateRaw"),
            _ => Err("unknown zlib operation".to_string()),
        }
    })?
    .map_err(|e| throw_io(vm, &e))?;

    alloc_u8_array(vm, out)
}
