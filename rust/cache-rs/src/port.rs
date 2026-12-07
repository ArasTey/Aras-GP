//! The Rust port of `engine/cache.py` (status parsing and TTL policy).

#![forbid(unsafe_code)]

use serde_json::{Value, json};

const CACHE_TTL_STATIC_LONG: i64 = 3600;
const CACHE_TTL_STATIC_MED: i64 = 1800;
const CACHE_TTL_MAX: i64 = 86400;
const STATIC_EXTS: [&str; 19] = [
    ".css", ".js", ".mjs", ".woff", ".woff2", ".ttf", ".eot", ".png", ".jpg", ".jpeg", ".gif",
    ".webp", ".svg", ".ico", ".mp3", ".mp4", ".webm", ".wasm", ".avif",
];
const STRIP_ON_STORE: [&[u8]; 2] = [b"set-cookie", b"set-cookie2"];

/// Python's `int()` refuses strings of more than this many digits (3.11+).
const MAX_STR_DIGITS: usize = 4300;

/// Code points of the digit zero of every Unicode decimal-digit (`Nd`) block, as in
/// Python 3.13's Unicode 15.1 database. Python's `\d` and `int()` accept all of them.
const ZEROS: [u32; 68] = [
    0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66,
    0xDE6, 0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
    0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
    0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0, 0x11650,
    0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x11F50, 0x16A60, 0x16AC0,
    0x16B50, 0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E950,
    0x1FBF0,
];

/// The value of a Unicode decimal digit, `None` for any other char.
fn digit_value(c: char) -> Option<u32> {
    let c = u32::from(c);
    let idx = ZEROS.partition_point(|&z| z <= c);
    let zero = ZEROS.get(idx.checked_sub(1)?)?;
    (c - zero < 10).then(|| c - zero)
}

/// Python's `str.isspace`, which is also what the `re` module's `\s` matches in a `str`.
fn is_py_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// ASCII whitespace as `bytes.strip()` and `int(bytes)` see it.
fn is_ascii_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// `bytes.strip()`: ASCII whitespace including the vertical tab.
fn trim_py_bytes(b: &[u8]) -> &[u8] {
    let start = b.iter().position(|&c| !is_ascii_ws(c)).unwrap_or(b.len());
    let end = b
        .iter()
        .rposition(|&c| !is_ascii_ws(c))
        .map_or(start, |i| i + 1);
    &b[start..end]
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// `int(bytes)`: the canonical decimal text of the value, `None` where Python raises.
fn py_int_text(raw: &[u8]) -> Option<String> {
    let mut s = trim_py_bytes(raw);
    let negative = s.first() == Some(&b'-');
    if matches!(s.first(), Some(b'-' | b'+')) {
        s = s.get(1..)?;
    }
    let mut digits = String::new();
    let mut prev_underscore = true; // a leading underscore is invalid
    for &b in s {
        match b {
            b'0'..=b'9' => {
                digits.push(char::from(b));
                prev_underscore = false;
            }
            b'_' if !prev_underscore => prev_underscore = true,
            _ => return None,
        }
    }
    if digits.is_empty() || prev_underscore || digits.len() > MAX_STR_DIGITS {
        return None;
    }
    let trimmed = digits.trim_start_matches('0');
    Some(match (trimmed.is_empty(), negative) {
        (true, _) => "0".to_string(),
        (false, true) => format!("-{trimmed}"),
        (false, false) => trimmed.to_string(),
    })
}

fn int_value(text: &str) -> Value {
    match text.parse::<i64>() {
        Ok(n) if n.unsigned_abs() <= 1 << 53 => json!(n),
        _ => json!({ "$int": text }),
    }
}

fn status_text(raw: &[u8]) -> Option<String> {
    let line_end = find(raw, b"\r\n").filter(|&i| i > 0).unwrap_or(64);
    let line = raw.get(..line_end).unwrap_or(raw);
    let mut parts = line.splitn(3, |&b| b == b' ');
    let proto = parts.next()?;
    let code = parts.next()?;
    if !proto.get(..5)?.eq_ignore_ascii_case(b"HTTP/") {
        return None;
    }
    py_int_text(code)
}

fn is_200(raw: &[u8]) -> bool {
    status_text(raw).is_some_and(|t| t == "200")
}

/// Port of `response_status` (`engine/cache.py:74`).
pub fn response_status(raw_response: Vec<u8>) -> Result<Value, String> {
    Ok(status_text(&raw_response).map_or_else(|| json!(0), |t| int_value(&t)))
}

/// Port of `is_cacheable_status` (`engine/cache.py:92`).
pub fn is_cacheable_status(raw_response: Vec<u8>) -> Result<bool, String> {
    Ok(is_200(&raw_response))
}

/// Port of `strip_uncacheable_headers` (`engine/cache.py:102`).
pub fn strip_uncacheable_headers(raw_response: Vec<u8>) -> Result<Vec<u8>, String> {
    let Some(split) = find(&raw_response, b"\r\n\r\n") else {
        return Ok(raw_response);
    };
    let (head, body) = raw_response.split_at(split);
    let mut out: Vec<u8> = Vec::with_capacity(raw_response.len());
    let mut rest = Some(head);
    let mut first = true;
    while let Some(chunk) = rest {
        let (line, next) = match find(chunk, b"\r\n") {
            Some(i) => (&chunk[..i], Some(&chunk[i + 2..])),
            None => (chunk, None),
        };
        rest = next;
        if !first {
            let name = line.split(|&b| b == b':').next().unwrap_or_default();
            let trimmed = trim_py_bytes(name);
            if STRIP_ON_STORE
                .iter()
                .any(|&h| trimmed.eq_ignore_ascii_case(h))
            {
                continue;
            }
            out.extend_from_slice(b"\r\n");
        }
        first = false;
        out.extend_from_slice(line);
    }
    out.extend_from_slice(body);
    Ok(out)
}

/// `max-age=(\d+)` over the lower-cased header: the number as `min(n, CACHE_TTL_MAX)`.
fn max_age(hdr: &str) -> Option<Result<i64, String>> {
    const KEY: &str = "max-age=";
    let mut pos = 0;
    while let Some(idx) = hdr[pos..].find(KEY) {
        let from = pos + idx + KEY.len();
        let mut count = 0usize;
        let mut n = 0i64;
        for d in hdr[from..].chars().map_while(digit_value) {
            count += 1;
            n = n
                .saturating_mul(10)
                .saturating_add(i64::from(d))
                .min(CACHE_TTL_MAX);
        }
        if count > 0 {
            if count > MAX_STR_DIGITS {
                return Some(Err(format!(
                    "ValueError: Exceeds the limit ({MAX_STR_DIGITS} digits) for integer string \
                     conversion: value has {count} digits; use sys.set_int_max_str_digits() to \
                     increase the limit"
                )));
            }
            return Some(Ok(n));
        }
        pos = from;
    }
    None
}

/// `content-type:\s*([^\r\n]+)`: the captured value, for the leftmost match.
fn content_type(hdr: &str) -> Option<&str> {
    const KEY: &str = "content-type:";
    let mut pos = 0;
    while let Some(idx) = hdr[pos..].find(KEY) {
        let from = pos + idx + KEY.len();
        let rest = &hdr[from..];
        let ws_len = rest
            .char_indices()
            .find(|&(_, c)| !is_py_space(c))
            .map_or(rest.len(), |(i, _)| i);
        let tail = &rest[ws_len..];
        if let Some(first) = tail.chars().next()
            && first != '\r'
            && first != '\n'
        {
            return Some(tail.split(['\r', '\n']).next().unwrap_or_default());
        }
        // `\s*` is greedy and gives characters back until `[^\r\n]+` can match.
        if let Some((rel, _)) = rest[..ws_len]
            .char_indices()
            .rfind(|&(_, c)| c != '\r' && c != '\n')
        {
            return Some(rest[rel..].split(['\r', '\n']).next().unwrap_or_default());
        }
        pos = from;
    }
    None
}

/// Port of `parse_ttl` (`engine/cache.py:118`).
pub fn parse_ttl(raw_response: Vec<u8>, url: String) -> Result<i64, String> {
    let Some(hdr_end) = find(&raw_response, b"\r\n\r\n") else {
        return Ok(0);
    };
    if !is_200(&raw_response) {
        return Ok(0);
    }
    let hdr = String::from_utf8_lossy(&raw_response[..hdr_end]).to_lowercase();
    if hdr.contains("no-store") || hdr.contains("private") {
        return Ok(0);
    }
    if let Some(age) = max_age(&hdr) {
        return age;
    }
    let path = url.split('?').next().unwrap_or_default().to_lowercase();
    if STATIC_EXTS.iter().any(|ext| path.ends_with(ext)) {
        return Ok(CACHE_TTL_STATIC_LONG);
    }
    let ct = content_type(&hdr).unwrap_or_default();
    if ct.contains("image/") || ct.contains("font/") {
        return Ok(CACHE_TTL_STATIC_LONG);
    }
    if ct.contains("text/css") || ct.contains("javascript") {
        return Ok(CACHE_TTL_STATIC_MED);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resp(head: &str) -> Vec<u8> {
        format!("HTTP/1.1 200 OK\r\n{head}\r\n\r\nbody").into_bytes()
    }

    #[test]
    fn status_parsing() {
        assert_eq!(
            response_status(b"HTTP/1.1 200 OK\r\n\r\n".to_vec()),
            Ok(json!(200))
        );
        assert_eq!(
            response_status(b"HTTP/2 404\r\n\r\n".to_vec()),
            Ok(json!(404))
        );
        assert_eq!(response_status(b"garbage".to_vec()), Ok(json!(0)));
        assert_eq!(response_status(b"HTTP/1.1 2_00".to_vec()), Ok(json!(200)));
        assert_eq!(response_status(b"HTTP/1.1 2__00".to_vec()), Ok(json!(0)));
        assert_eq!(
            response_status(b"HTTP/1.1 99999999999999999999".to_vec()),
            Ok(json!({"$int": "99999999999999999999"}))
        );
    }

    #[test]
    fn only_200_is_cacheable() {
        assert_eq!(is_cacheable_status(resp("")), Ok(true));
        assert_eq!(
            is_cacheable_status(b"HTTP/1.1 206 P\r\n\r\n".to_vec()),
            Ok(false)
        );
    }

    #[test]
    fn strips_cookies_only() {
        let raw = b"HTTP/1.1 200 OK\r\nSet-Cookie: a=b\r\nVary: Accept\r\n SET-COOKIE2 : x\r\n\r\nSet-Cookie: body".to_vec();
        let want = b"HTTP/1.1 200 OK\r\nVary: Accept\r\n\r\nSet-Cookie: body".to_vec();
        assert_eq!(strip_uncacheable_headers(raw), Ok(want));
    }

    #[test]
    fn ttl_policy() {
        let ttl = |h: &str, url: &str| parse_ttl(resp(h), url.to_string());
        assert_eq!(ttl("Cache-Control: no-store", "https://x/a.css"), Ok(0));
        assert_eq!(
            ttl("Cache-Control: max-age=999999", "https://x/a"),
            Ok(86400)
        );
        assert_eq!(
            ttl("Cache-Control: max-age=\u{660}\u{666}", "https://x/a"),
            Ok(6)
        );
        assert_eq!(ttl("", "https://x/a.PNG?x=1"), Ok(3600));
        assert_eq!(ttl("Content-Type: text/css", "https://x/a"), Ok(1800));
        assert_eq!(ttl("Content-Type:\nimage/png", "https://x/a"), Ok(3600));
        assert_eq!(ttl("Content-Type: text/html", "https://x/a"), Ok(0));
        assert!(ttl(&format!("Cache-Control: max-age={}", "9".repeat(4301)), "u").is_err());
    }
}
