//! A small JSON value type with a parser and encoders.
//!
//! The parser keeps object keys in the order written, duplicates included, and keeps each
//! number's exact text. When the input is not JSON it reports the byte offset of the problem
//! and what it expected there, so a checker can point at the page line and column.

use std::fmt::Write as _;

/// The deepest nesting of lists and objects the parser accepts.
pub const MAX_DEPTH: usize = 128;

/// A parsed JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// A number, as the exact text it was written with.
    Number(String),
    Str(String),
    Array(Vec<Value>),
    /// Key and value pairs in the order written, duplicates included.
    Object(Vec<(String, Value)>),
}

/// Why a text is not JSON: the byte offset of the problem and what was expected there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub at: usize,
    pub expected: &'static str,
}

impl ParseError {
    /// The one-based line and byte column of the problem in `src`.
    pub fn location(&self, src: &str) -> (usize, usize) {
        let mut line = 1;
        let mut column = 1;
        for &b in &src.as_bytes()[..self.at.min(src.len())] {
            if b == b'\n' {
                line += 1;
                column = 1;
            } else {
                column += 1;
            }
        }
        (line, column)
    }
}

impl Value {
    /// Parses `text` as one JSON value with only whitespace around it.
    pub fn parse(text: &str) -> Result<Value, ParseError> {
        let mut p = Parser { b: text.as_bytes(), i: 0 };
        let v = p.value(0)?;
        p.skip_ws();
        if p.i < p.b.len() {
            return Err(p.bad("end of input"));
        }
        Ok(v)
    }

    /// The value under `key` when this is an object. For duplicate keys the last one wins.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(pairs) => pairs.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Value::Object(_))
    }

    /// `self` as compact JSON, such as `{"a":[1,2]}`.
    pub fn encode(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, None, 0);
        out
    }

    /// `self` as JSON indented by two spaces per level, without a trailing newline.
    pub fn encode_pretty(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, Some(2), 0);
        out
    }

    fn write(&self, out: &mut String, indent: Option<usize>, depth: usize) {
        let newline = |out: &mut String, depth: usize| {
            if let Some(n) = indent {
                out.push('\n');
                out.extend(std::iter::repeat_n(' ', n * depth));
            }
        };
        match self {
            Value::Null => out.push_str("null"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Number(n) => out.push_str(n),
            Value::Str(s) => write_str(out, s),
            Value::Array(items) if items.is_empty() => out.push_str("[]"),
            Value::Object(pairs) if pairs.is_empty() => out.push_str("{}"),
            Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    newline(out, depth + 1);
                    item.write(out, indent, depth + 1);
                }
                newline(out, depth);
                out.push(']');
            }
            Value::Object(pairs) => {
                out.push('{');
                for (i, (k, v)) in pairs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    newline(out, depth + 1);
                    write_str(out, k);
                    out.push(':');
                    if indent.is_some() {
                        out.push(' ');
                    }
                    v.write(out, indent, depth + 1);
                }
                newline(out, depth);
                out.push('}');
            }
        }
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::Str(s.to_string())
    }
}

impl From<u64> for Value {
    fn from(n: u64) -> Value {
        Value::Number(n.to_string())
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}

fn write_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn bad(&self, expected: &'static str) -> ParseError {
        ParseError { at: self.i, expected }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, ParseError> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.object(depth + 1),
            Some(b'[') => self.array(depth + 1),
            Some(b'"') => Ok(Value::Str(self.string()?)),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'n') => self.literal("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(self.bad("a JSON value")),
        }
    }

    fn literal(&mut self, word: &str, v: Value) -> Result<Value, ParseError> {
        if self.b[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(v)
        } else {
            Err(self.bad("a JSON value"))
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.i;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.i += 1;
        }
        self.i - start
    }

    fn number(&mut self) -> Result<Value, ParseError> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        let int_start = self.i;
        let n = self.digits();
        if n == 0 || (n > 1 && self.b[int_start] == b'0') {
            self.i = start;
            return Err(self.bad("a JSON value"));
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            if self.digits() == 0 {
                self.i = start;
                return Err(self.bad("a JSON value"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if self.digits() == 0 {
                self.i = start;
                return Err(self.bad("a JSON value"));
            }
        }
        // Only ASCII bytes were consumed, so this slice is valid UTF-8.
        Ok(Value::Number(String::from_utf8_lossy(&self.b[start..self.i]).into_owned()))
    }

    fn hex4(&mut self) -> Option<u32> {
        let digits = self.b.get(self.i..self.i + 4)?;
        let s = std::str::from_utf8(digits).ok()?;
        let v = u32::from_str_radix(s, 16).ok()?;
        self.i += 4;
        Some(v)
    }

    /// Reads a string starting at its opening quote.
    fn string(&mut self) -> Result<String, ParseError> {
        if self.peek() != Some(b'"') {
            return Err(self.bad("str"));
        }
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(c) = self.peek() else { return Err(self.bad("str")) };
            match c {
                b'"' => {
                    self.i += 1;
                    break;
                }
                b'\\' => {
                    let esc_at = self.i;
                    self.i += 1;
                    let e = self.peek();
                    self.i += 1;
                    let ch = match e {
                        Some(b'"') => '"',
                        Some(b'\\') => '\\',
                        Some(b'/') => '/',
                        Some(b'b') => '\u{8}',
                        Some(b'f') => '\u{c}',
                        Some(b'n') => '\n',
                        Some(b'r') => '\r',
                        Some(b't') => '\t',
                        Some(b'u') => self.unicode_escape().ok_or(ParseError { at: esc_at, expected: "str" })?,
                        _ => return Err(ParseError { at: esc_at, expected: "str" }),
                    };
                    let mut buf = [0; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                0..=0x1f => return Err(self.bad("str")),
                _ => {
                    out.push(c);
                    self.i += 1;
                }
            }
        }
        // The input is a `&str` and escapes add whole characters, so this never replaces.
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// Reads the digits of `\uXXXX`, and a following low surrogate escape when needed.
    fn unicode_escape(&mut self) -> Option<char> {
        let hi = self.hex4()?;
        if !(0xD800..0xDC00).contains(&hi) {
            return char::from_u32(hi);
        }
        if !self.b[self.i..].starts_with(b"\\u") {
            return None;
        }
        self.i += 2;
        let lo = self.hex4()?;
        if !(0xDC00..0xE000).contains(&lo) {
            return None;
        }
        char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00))
    }

    fn array(&mut self, depth: usize) -> Result<Value, ParseError> {
        if depth > MAX_DEPTH {
            return Err(self.bad("at most 128 levels of nesting"));
        }
        self.i += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Ok(Value::Array(items));
                }
                _ => return Err(self.bad("`,` or `]`")),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, ParseError> {
        if depth > MAX_DEPTH {
            return Err(self.bad("at most 128 levels of nesting"));
        }
        self.i += 1;
        let mut pairs = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(Value::Object(pairs));
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.bad("`:`"));
            }
            self.i += 1;
            let v = self.value(depth)?;
            pairs.push((key, v));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(Value::Object(pairs));
                }
                _ => return Err(self.bad("`,` or `}`")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(text: &str) -> (usize, &'static str) {
        let e = Value::parse(text).unwrap_err();
        (e.at, e.expected)
    }

    #[test]
    fn parses_values_and_keeps_number_text_and_key_order() {
        let v = Value::parse(r#" {"b": [1.50, -2e3, true, null], "a": "x\u00e9\ud83d\ude00\n"} "#).unwrap();
        assert_eq!(v.encode(), "{\"b\":[1.50,-2e3,true,null],\"a\":\"xé😀\\n\"}");
        assert_eq!(v.get("a").and_then(Value::as_str), Some("xé😀\n"));
    }

    #[test]
    fn last_duplicate_key_wins() {
        let v = Value::parse(r#"{"k": 1, "k": 2}"#).unwrap();
        assert_eq!(v.get("k"), Some(&Value::Number("2".into())));
    }

    #[test]
    fn errors_name_the_offset_and_what_was_expected() {
        assert_eq!(err(""), (0, "a JSON value"));
        assert_eq!(err("{\"a\":1,}"), (7, "str"));
        assert_eq!(err("{\"a\" 1}"), (5, "`:`"));
        assert_eq!(err("{\"a\":1 \"b\"}"), (7, "`,` or `}`"));
        assert_eq!(err("[1 2]"), (3, "`,` or `]`"));
        assert_eq!(err("[01]"), (1, "a JSON value"));
        assert_eq!(err("[tru]"), (1, "a JSON value"));
        assert_eq!(err("{\"a\":1} x"), (8, "end of input"));
        assert_eq!(err("\"bad \\q\""), (5, "str"));
        assert_eq!(err("\"open"), (5, "str"));
        let deep = "[".repeat(MAX_DEPTH + 1);
        assert_eq!(err(&deep), (MAX_DEPTH, "at most 128 levels of nesting"));
    }

    #[test]
    fn location_counts_lines_and_byte_columns() {
        let src = "{\n  \"é\": ,\n}";
        let e = Value::parse(src).unwrap_err();
        assert_eq!(e.location(src), (2, 9));
    }

    #[test]
    fn pretty_output_indents_two_spaces() {
        let v = Value::parse(r#"{"a": [1, {}], "b": [], "c": {"d": "\"q\""}}"#).unwrap();
        assert_eq!(
            v.encode_pretty(),
            "{\n  \"a\": [\n    1,\n    {}\n  ],\n  \"b\": [],\n  \"c\": {\n    \"d\": \"\\\"q\\\"\"\n  }\n}"
        );
        assert_eq!(Value::parse(&v.encode_pretty()).unwrap(), v);
    }
}
