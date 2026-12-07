//! The Rust port of `engine/codec.py`.

#![forbid(unsafe_code)]

use flate2::{Decompress, FlushDecompress, Status};

/// `_MAX_LAYERS` in the source.
const MAX_LAYERS: i64 = 8;

/// Python's `str.isspace` for one char (differs from Rust's `char::is_whitespace`
/// by `\x1c`-`\x1f`).
fn is_py_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

fn py_strip(s: &str) -> &str {
    s.trim_matches(is_py_space)
}

/// Inflate one deflate stream. Returns the output and the bytes left after it.
fn inflate(data: &[u8], zlib_wrapper: bool) -> Option<(Vec<u8>, &[u8])> {
    let mut d = Decompress::new(zlib_wrapper);
    let mut out = Vec::new();
    let mut buf = vec![0u8; 65536];
    loop {
        let (in_before, out_before) = (d.total_in(), d.total_out());
        let input = data.get(usize::try_from(in_before).ok()?..)?;
        let status = d.decompress(input, &mut buf, FlushDecompress::None).ok()?;
        let produced = usize::try_from(d.total_out() - out_before).ok()?;
        out.extend_from_slice(buf.get(..produced)?);
        match status {
            Status::StreamEnd => {
                return Some((out, data.get(usize::try_from(d.total_in()).ok()?..)?));
            }
            // No input used and no output made: the stream is truncated.
            Status::Ok | Status::BufError if d.total_in() == in_before && produced == 0 => {
                return None;
            }
            Status::Ok | Status::BufError => {}
        }
    }
}

/// `_read_gzip_header`: the offset of the deflate data, `None` where Python raises.
fn gzip_header_len(data: &[u8]) -> Option<usize> {
    if data.get(..2)? != [0x1f, 0x8b] {
        return None;
    }
    let fixed = data.get(2..10)?;
    if fixed[0] != 8 {
        return None;
    }
    let flag = fixed[1];
    let mut pos = 10usize;
    if flag & 4 != 0 {
        let len = usize::from(u16::from_le_bytes([*data.get(pos)?, *data.get(pos + 1)?]));
        pos = pos.checked_add(2)?.checked_add(len)?;
        if pos > data.len() {
            return None;
        }
    }
    for bit in [8u8, 16] {
        if flag & bit != 0 {
            while let Some(&b) = data.get(pos) {
                pos += 1;
                if b == 0 {
                    break;
                }
            }
        }
    }
    if flag & 2 != 0 {
        pos = pos.checked_add(2)?;
        if pos > data.len() {
            return None;
        }
    }
    Some(pos)
}

/// `gzip.decompress` (multi-member, CRC and length checked).
fn gzip_decompress(mut data: &[u8]) -> Option<Vec<u8>> {
    let mut all = Vec::new();
    loop {
        if data.is_empty() {
            return Some(all);
        }
        let start = gzip_header_len(data)?;
        let (out, rest) = inflate(data.get(start..)?, false)?;
        let trailer = rest.get(..8)?;
        let crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
        let len = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
        if crc != crc32fast::hash(&out) {
            return None;
        }
        if u64::from(len) != (out.len() as u64 & 0xffff_ffff) {
            return None;
        }
        all.extend_from_slice(&out);
        let tail = rest.get(8..)?;
        let skip = tail.iter().take_while(|&&b| b == 0).count();
        data = tail.get(skip..)?;
    }
}

fn brotli_decompress(body: &[u8]) -> Option<Vec<u8>> {
    use brotli::enc::StandardAlloc;
    use brotli::{BrotliDecompressStream, BrotliResult, BrotliState, HeapAlloc};
    let mut state = BrotliState::new(
        StandardAlloc::default(),
        StandardAlloc::default(),
        HeapAlloc::default(),
    );
    let mut out = Vec::new();
    let mut buf = vec![0u8; 65536];
    let (mut in_off, mut total_out) = (0usize, 0usize);
    loop {
        let (mut avail_in, mut out_off) = (body.len() - in_off, 0usize);
        let res = BrotliDecompressStream(
            &mut avail_in,
            &mut in_off,
            body,
            &mut buf.len(),
            &mut out_off,
            &mut buf,
            &mut total_out,
            &mut state,
        );
        out.extend_from_slice(buf.get(..out_off)?);
        match res {
            // Python's brotli module rejects bytes after the stream.
            BrotliResult::ResultSuccess => return (in_off == body.len()).then_some(out),
            BrotliResult::NeedsMoreOutput => {}
            BrotliResult::NeedsMoreInput | BrotliResult::ResultFailure => return None,
        }
    }
}

fn zstd_decompress(body: &[u8]) -> Option<Vec<u8>> {
    let size = zstd::zstd_safe::get_frame_content_size(body).ok()??;
    // python-zstandard answers an empty frame without reading its blocks.
    if size == 0 {
        return Some(Vec::new());
    }
    // It decodes the first frame and ignores what follows it.
    let frame = body.get(..zstd::zstd_safe::find_frame_compressed_size(body).ok()?)?;
    let out = zstd::bulk::decompress(frame, usize::try_from(size).ok()?).ok()?;
    (out.len() as u64 == size).then_some(out)
}

/// One non-stacked coding; `None` is "decompression failed".
fn decode_one(body: &[u8], enc: &str) -> Option<Vec<u8>> {
    match enc {
        "gzip" => gzip_decompress(body),
        "deflate" => inflate(body, true)
            .or_else(|| inflate(body, false))
            .map(|(out, _)| out),
        "br" => brotli_decompress(body),
        "zstd" => zstd_decompress(body),
        _ => Some(body.to_vec()),
    }
}

fn decode_inner(body: Vec<u8>, encoding: &str, depth: i64) -> Vec<u8> {
    if body.is_empty() {
        return body;
    }
    let enc = py_strip(encoding).to_lowercase();
    if enc.is_empty() || enc == "identity" {
        return body;
    }
    if enc.contains(',') {
        let layers: Vec<&str> = enc
            .split(',')
            .map(py_strip)
            .filter(|s| !s.is_empty())
            .collect();
        if i64::try_from(layers.len()).is_ok_and(|n| n > depth) {
            return body;
        }
        return layers
            .iter()
            .rev()
            .fold(body, |acc, layer| decode_inner(acc, layer, depth));
    }
    decode_one(&body, &enc).unwrap_or(body)
}

/// Port of `decode` (`engine/codec.py:57`).
///
/// `depth` defaults to `_MAX_LAYERS` in the source.
pub fn decode(
    body: Vec<u8>,
    encoding: Option<String>,
    depth: Option<i64>,
) -> Result<Vec<u8>, String> {
    Ok(decode_inner(
        body,
        encoding.as_deref().unwrap_or(""),
        depth.unwrap_or(MAX_LAYERS),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_cases() {
        assert_eq!(
            decode(b"data".to_vec(), Some("brMadness".into()), None),
            Ok(b"data".to_vec())
        );
        assert_eq!(decode(b"data".to_vec(), None, None), Ok(b"data".to_vec()));
        assert_eq!(decode(vec![], Some("gzip".into()), None), Ok(vec![]));
        assert_eq!(
            decode(b"x".to_vec(), Some(" Identity ".into()), None),
            Ok(b"x".to_vec())
        );
        assert_eq!(
            decode(b"\x00\xff not gzip".to_vec(), Some("gzip".into()), None),
            Ok(b"\x00\xff not gzip".to_vec())
        );
    }

    #[test]
    fn raw_deflate_fallback() {
        // raw deflate of "abc"
        let raw = vec![0x4b, 0x4c, 0x4a, 0x06, 0x00];
        assert_eq!(
            decode(raw, Some("deflate".into()), None),
            Ok(b"abc".to_vec())
        );
    }

    #[test]
    fn depth_cap_passes_through() {
        assert_eq!(
            decode(b"x".to_vec(), Some("gzip, gzip, gzip".into()), Some(2)),
            Ok(b"x".to_vec())
        );
    }

    #[test]
    fn python_whitespace() {
        assert_eq!(py_strip("\x1fgzip\x1c"), "gzip");
    }

    #[test]
    fn output_beyond_one_buffer() {
        use std::io::Write;
        let payload = vec![b'x'; 200_000];
        let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        assert!(e.write_all(&payload).is_ok());
        let z = e.finish().unwrap_or_default();
        assert_eq!(decode(z, Some("deflate".into()), None), Ok(payload));
    }
}
