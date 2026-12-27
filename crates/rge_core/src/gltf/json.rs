//! Small RFC 8259 JSON parser for glTF files.

use std::collections::BTreeMap;

/// Maximum nesting depth of objects and arrays.
const MAX_DEPTH: usize = 64;

/// A parsed JSON value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

impl JsonValue {
    pub fn as_object(&self) -> Option<&BTreeMap<String, JsonValue>> {
        match self {
            JsonValue::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(arr) => Some(arr),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            JsonValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            JsonValue::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        let n = self.as_f64()?;
        let f = n as f32;
        f.is_finite().then_some(f)
    }

    pub fn as_u32(&self) -> Option<u32> {
        let n = self.as_f64()?;
        if n >= 0.0 && n <= u32::MAX as f64 && n.fract() == 0.0 {
            Some(n as u32)
        } else {
            None
        }
    }

    pub fn as_usize(&self) -> Option<usize> {
        // Exact integer range of IEEE-754 f64 is up to 2^53.
        let n = self.as_f64()?;
        let max = (1u64 << 53).min(usize::MAX as u64) as f64;
        if n >= 0.0 && n <= max && n.fract() == 0.0 {
            Some(n as usize)
        } else {
            None
        }
    }
}

/// Parses a UTF-8 JSON document.
pub(crate) fn parse_bytes(bytes: &[u8]) -> Result<JsonValue, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|e| format!("invalid UTF-8 at byte {}: {e}", e.valid_up_to()))?;
    parse_str(text)
}

/// Parses a JSON string.
pub(crate) fn parse_str(input: &str) -> Result<JsonValue, String> {
    let mut parser = Parser {
        input,
        bytes: input.as_bytes(),
        pos: 0,
        depth: 0,
    };
    parser.skip_ws();
    let value = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos < parser.bytes.len() {
        return Err(parser.err("unexpected trailing characters"));
    }
    Ok(value)
}

struct Parser<'a> {
    input: &'a str,
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn err(&self, msg: impl std::fmt::Display) -> String {
        let (line, col) = line_col(self.input, self.pos);
        format!("JSON error at line {line}, column {col}: {msg}")
    }

    fn err_at(&self, pos: usize, msg: impl std::fmt::Display) -> String {
        let (line, col) = line_col(self.input, pos);
        format!("JSON error at line {line}, column {col}: {msg}")
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self) -> Result<JsonValue, String> {
        let Some(b) = self.peek() else {
            return Err(self.err("unexpected end of input"));
        };
        match b {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(JsonValue::String),
            b't' => self.parse_literal(b"true", JsonValue::Bool(true)),
            b'f' => self.parse_literal(b"false", JsonValue::Bool(false)),
            b'n' => self.parse_literal(b"null", JsonValue::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(self.err(format!("unexpected byte 0x{b:02x}"))),
        }
    }

    fn parse_literal(&mut self, expected: &[u8], value: JsonValue) -> Result<JsonValue, String> {
        if self
            .bytes
            .get(self.pos..)
            .is_some_and(|rest| rest.starts_with(expected))
        {
            self.pos += expected.len();
            Ok(value)
        } else {
            Err(self.err("invalid token"))
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err("maximum nesting depth exceeded"));
        }
        self.pos += 1; // '{'
        self.skip_ws();
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            if self.peek() != Some(b'"') {
                return Err(self.err("expected string key in object"));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.err("expected ':' after object key"));
            }
            self.pos += 1;
            self.skip_ws();
            let val = self.parse_value()?;
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                }
                Some(b'}') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(JsonValue::Object(map));
                }
                _ => return Err(self.err("expected ',' or '}' in object")),
            }
        }
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err("maximum nesting depth exceeded"));
        }
        self.pos += 1; // '['
        self.skip_ws();
        let mut arr = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(JsonValue::Array(arr));
        }
        loop {
            let val = self.parse_value()?;
            arr.push(val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                }
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(JsonValue::Array(arr));
                }
                _ => return Err(self.err("expected ',' or ']' in array")),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        let start = self.pos;
        self.pos += 1; // '"'
        let mut out = String::new();
        let mut chunk_start = self.pos;
        while let Some(b) = self.peek() {
            match b {
                b'"' => {
                    out.push_str(&self.input[chunk_start..self.pos]);
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    out.push_str(&self.input[chunk_start..self.pos]);
                    self.pos += 1;
                    let esc_pos = self.pos;
                    let Some(esc) = self.peek() else {
                        return Err(self.err_at(start, "unterminated string escape"));
                    };
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\x08'),
                        b'f' => out.push('\x0C'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4(esc_pos)?;
                            let ch = if (0xD800..=0xDBFF).contains(&code) {
                                // High surrogate: must be followed by a low surrogate.
                                let low_pos = self.pos;
                                if !self
                                    .bytes
                                    .get(self.pos..)
                                    .is_some_and(|rest| rest.starts_with(b"\\u"))
                                {
                                    return Err(self.err_at(
                                        low_pos,
                                        "unpaired high UTF-16 surrogate in string",
                                    ));
                                }
                                self.pos += 2;
                                let low = self.parse_hex4(low_pos)?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(self.err_at(
                                        low_pos,
                                        "expected low UTF-16 surrogate after high surrogate",
                                    ));
                                }
                                let cp = 0x10000
                                    + (((u32::from(code) - 0xD800) << 10)
                                        | (u32::from(low) - 0xDC00));
                                char::from_u32(cp)
                                    .ok_or_else(|| self.err_at(esc_pos, "invalid code point"))?
                            } else if (0xDC00..=0xDFFF).contains(&code) {
                                return Err(self.err_at(
                                    esc_pos,
                                    "unexpected lone low UTF-16 surrogate in string",
                                ));
                            } else {
                                char::from_u32(u32::from(code))
                                    .ok_or_else(|| self.err_at(esc_pos, "invalid code point"))?
                            };
                            out.push(ch);
                        }
                        _ => {
                            return Err(self.err_at(
                                esc_pos,
                                format!("invalid escape sequence '\\{}'", esc as char),
                            ));
                        }
                    }
                    chunk_start = self.pos;
                }
                0x00..=0x1F => {
                    return Err(self.err("unescaped control character in string"));
                }
                _ => {
                    self.pos += 1;
                }
            }
        }
        Err(self.err_at(start, "unterminated string"))
    }

    fn parse_hex4(&mut self, err_pos: usize) -> Result<u16, String> {
        let Some(slice) = self.bytes.get(self.pos..self.pos + 4) else {
            return Err(self.err_at(err_pos, "incomplete \\uXXXX escape"));
        };
        let mut val: u16 = 0;
        for &b in slice {
            let digit = match b {
                b'0'..=b'9' => u16::from(b - b'0'),
                b'a'..=b'f' => u16::from(b - b'a' + 10),
                b'A'..=b'F' => u16::from(b - b'A' + 10),
                _ => return Err(self.err_at(err_pos, "invalid hex digit in \\uXXXX escape")),
            };
            val = (val << 4) | digit;
        }
        self.pos += 4;
        Ok(val)
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(self.err("leading zeros are not allowed in JSON numbers"));
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.err("expected digit in number")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("expected digit after decimal point"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("expected digit in exponent"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let slice = &self.input[start..self.pos];
        let num: f64 = slice
            .parse()
            .map_err(|_| self.err_at(start, format!("invalid number '{slice}'")))?;
        if !num.is_finite() {
            return Err(self.err_at(start, format!("number out of range '{slice}'")));
        }
        Ok(JsonValue::Number(num))
    }
}

/// 1-based `(line, column)` at byte offset `pos` in `input`.
fn line_col(input: &str, pos: usize) -> (usize, usize) {
    let clamped = pos.min(input.len());
    let mut line = 1;
    let mut col = 1;
    for b in input.as_bytes()[..clamped].iter().copied() {
        if b == b'\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_escapes_and_surrogate_pairs() {
        let v = parse_str(r#"{"s":"a\"\\\/\b\f\n\r\t\u0041\uD83D\uDE00"}"#).unwrap();
        let s = v.as_object().unwrap().get("s").unwrap().as_str().unwrap();
        assert_eq!(s, "a\"\\/\x08\x0C\n\r\tA😀");
    }

    #[test]
    fn rejects_bad_surrogates_and_control_chars() {
        assert!(parse_str(r#""\uD800""#).is_err());
        assert!(parse_str(r#""\uD800\u0041""#).is_err());
        assert!(parse_str(r#""\uDC00""#).is_err());
        assert!(parse_str("\"a\nb\"").is_err());
    }

    #[test]
    fn enforces_depth_limit() {
        let deep = format!("{}{}", "[".repeat(MAX_DEPTH + 1), "]".repeat(MAX_DEPTH + 1));
        let err = parse_str(&deep).unwrap_err();
        assert!(err.contains("depth"), "{err}");
    }

    #[test]
    fn reports_error_location() {
        let err = parse_str("{\n  \"a\": [1, 2, ]\n}").unwrap_err();
        assert!(err.contains("line 2"), "{err}");
    }
}
