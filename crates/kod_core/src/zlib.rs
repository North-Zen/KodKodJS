//! Zlib and Gzip compression/decompression for KodKodJS

use flate2::read::{DeflateDecoder, GzDecoder};
use flate2::write::{DeflateEncoder, GzEncoder};
use flate2::Compression;
use std::io::{Read, Write};

pub const DEFAULT_MAX_OUTPUT_LENGTH: usize = 64 * 1024 * 1024; // 64 MiB

pub fn gzip_compress(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).map_err(|e| e.to_string())?;
    encoder.finish().map_err(|e| e.to_string())
}

pub fn gzip_decompress(bytes: &[u8]) -> Result<Vec<u8>, String> {
    gzip_decompress_with_limit(bytes, DEFAULT_MAX_OUTPUT_LENGTH)
}

pub fn gzip_decompress_with_limit(bytes: &[u8], max_output_len: usize) -> Result<Vec<u8>, String> {
    let decoder = GzDecoder::new(bytes);
    let mut output = Vec::new();
    decoder
        .take((max_output_len as u64).saturating_add(1))
        .read_to_end(&mut output)
        .map_err(|e| e.to_string())?;
    if output.len() > max_output_len {
        return Err(format!(
            "ERR_BUFFER_OUT_OF_BOUNDS: Gzip output exceeds maxOutputLength ({} bytes)",
            max_output_len
        ));
    }
    Ok(output)
}

pub fn deflate_compress(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).map_err(|e| e.to_string())?;
    encoder.finish().map_err(|e| e.to_string())
}

pub fn deflate_decompress(bytes: &[u8]) -> Result<Vec<u8>, String> {
    deflate_decompress_with_limit(bytes, DEFAULT_MAX_OUTPUT_LENGTH)
}

pub fn deflate_decompress_with_limit(
    bytes: &[u8],
    max_output_len: usize,
) -> Result<Vec<u8>, String> {
    let decoder = DeflateDecoder::new(bytes);
    let mut output = Vec::new();
    decoder
        .take((max_output_len as u64).saturating_add(1))
        .read_to_end(&mut output)
        .map_err(|e| e.to_string())?;
    if output.len() > max_output_len {
        return Err(format!(
            "ERR_BUFFER_OUT_OF_BOUNDS: Deflate output exceeds maxOutputLength ({} bytes)",
            max_output_len
        ));
    }
    Ok(output)
}

pub fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{:02x}", b);
    }
    s
}

pub fn hex_to_bytes(hex: &str) -> Option<Vec<u8>> {
    if !hex.is_ascii() || !hex.len().is_multiple_of(2) {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decompress_enforces_max_output_length() {
        let raw = vec![b'A'; 1024];
        let gz = gzip_compress(&raw).unwrap();
        assert_eq!(gzip_decompress_with_limit(&gz, 1024).unwrap(), raw);
        let err = gzip_decompress_with_limit(&gz, 512).unwrap_err();
        assert!(err.contains("maxOutputLength"), "got: {}", err);

        let df = deflate_compress(&raw).unwrap();
        assert_eq!(deflate_decompress_with_limit(&df, 1024).unwrap(), raw);
        let err2 = deflate_decompress_with_limit(&df, 512).unwrap_err();
        assert!(err2.contains("maxOutputLength"), "got: {}", err2);
    }

    #[test]
    fn js_gunzip_sync_respects_max_output_length() {
        let mut rt = crate::Runtime::new(crate::RuntimeConfig::default()).expect("Runtime::new");
        let script = r#"
            const zlib = require('node:zlib');
            const gz = zlib.gzipSync('A'.repeat(256));
            const ok = zlib.gunzipSync(gz, { maxOutputLength: 256 }).length === 256;
            let threw = false;
            try {
                zlib.gunzipSync(gz, { maxOutputLength: 64 });
            } catch (e) {
                threw = String(e).includes('maxOutputLength');
            }
            module.exports = (ok && threw);
        "#;
        let out = rt
            .execute_script(script, "test_zlib_limit.js")
            .expect("script should execute");
        assert!(matches!(out, crate::JsResult::Boolean(true)));
    }

    #[test]
    fn hex_to_bytes_rejects_non_ascii_without_panic() {
        assert!(hex_to_bytes("aéb").is_none());
        assert!(hex_to_bytes("é").is_none());
        assert_eq!(hex_to_bytes("48656c6c6f"), Some(b"Hello".to_vec()));
    }
}
