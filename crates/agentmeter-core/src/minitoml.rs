//! The small subset of TOML that `agentmeter.toml` uses, read without a dependency.
//!
//! Supported: comments, `[table]` and `[[array.of.tables]]` headers (dotted names are kept as one
//! name, nothing is nested), `key = value` with a bare key and a basic or literal one-line
//! string, a number, `true`/`false` or a bare date (`2026-12-01`, kept as text). Everything else
//! (arrays, inline tables, multi-line strings, dotted or quoted keys, `inf`/`nan`) is an error
//! that names the line: a file is never half-understood.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Num(f64),
    Bool(bool),
}

pub type Table = BTreeMap<String, Value>;

#[derive(Debug, Default)]
pub struct Document {
    /// Keys before the first header.
    pub root: Table,
    pub tables: BTreeMap<String, Table>,
    pub arrays: BTreeMap<String, Vec<Table>>,
}

enum Current {
    Root,
    Table(String),
    Array(String),
}

/// `text` without a trailing `# comment`; a `#` inside a string does not start one.
fn strip_comment(text: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in text.char_indices() {
        match quote {
            Some(q) => {
                if escaped {
                    escaped = false;
                } else if c == '\\' && q == '"' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' => return &text[..i],
            None => {}
        }
    }
    text
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.split('.').all(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        })
}

fn is_date(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

fn parse_value(text: &str) -> Result<Value, String> {
    if let Some(rest) = text.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => {
                    return if chars.as_str().trim().is_empty() {
                        Ok(Value::Str(out))
                    } else {
                        Err("text after the string (multi-line strings are not supported)".into())
                    };
                }
                '\\' => match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    _ => return Err("unsupported escape in a string".into()),
                },
                c => out.push(c),
            }
        }
        return Err("string is not closed".into());
    }
    if let Some(rest) = text.strip_prefix('\'') {
        return match rest.split_once('\'') {
            Some((s, tail)) if tail.trim().is_empty() => Ok(Value::Str(s.to_owned())),
            _ => Err("string is not closed or has text after it".into()),
        };
    }
    match text {
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        _ => {}
    }
    if is_date(text) {
        return Ok(Value::Str(text.to_owned()));
    }
    let numeric = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E' | '_'));
    match numeric.then(|| text.replace('_', "").parse::<f64>()) {
        Some(Ok(n)) if n.is_finite() => Ok(Value::Num(n)),
        _ => Err(format!(
            "`{text}` is not a string, number, true/false or date (arrays and inline tables are not supported)"
        )),
    }
}

pub fn parse(text: &str) -> Result<Document, String> {
    let mut doc = Document::default();
    let mut current = Current::Root;
    for (index, raw) in text.lines().enumerate() {
        let n = index + 1;
        let fail = |reason: String| format!("line {n}: {reason}");
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(inner) = line.strip_prefix("[[") {
            let name = inner
                .strip_suffix("]]")
                .map(str::trim)
                .filter(|s| valid_name(s))
                .ok_or_else(|| fail("bad array-of-tables header".into()))?;
            doc.arrays
                .entry(name.to_owned())
                .or_default()
                .push(Table::new());
            current = Current::Array(name.to_owned());
        } else if let Some(inner) = line.strip_prefix('[') {
            let name = inner
                .strip_suffix(']')
                .map(str::trim)
                .filter(|s| valid_name(s))
                .ok_or_else(|| fail("bad table header".into()))?;
            if doc.tables.insert(name.to_owned(), Table::new()).is_some() {
                return Err(fail(format!("table [{name}] appears twice")));
            }
            current = Current::Table(name.to_owned());
        } else {
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| fail("expected `key = value`".into()))?;
            let key = key.trim();
            if key.is_empty()
                || !key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err(fail(format!(
                    "`{key}` is not a bare key (dotted and quoted keys are not supported)"
                )));
            }
            let value = parse_value(value.trim()).map_err(fail)?;
            let table = match &current {
                Current::Root => &mut doc.root,
                Current::Table(name) => doc.tables.get_mut(name).expect("header inserted it"),
                Current::Array(name) => doc
                    .arrays
                    .get_mut(name)
                    .and_then(|a| a.last_mut())
                    .expect("header pushed it"),
            };
            if table.insert(key.to_owned(), value).is_some() {
                return Err(fail(format!("key `{key}` appears twice")));
            }
        }
    }
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_supported_subset() {
        let doc = parse(
            "top = 1\n# comment\n[a.b]\ns = \"x # not a comment\" # comment\nn = 1_000.5\nd = 2026-12-01\nt = true\nl = 'lit'\n\n[[m]]\nk = \"1\"\n[[m]]\nk = \"2\"\n",
        )
        .unwrap();
        assert_eq!(doc.root["top"], Value::Num(1.0));
        let t = &doc.tables["a.b"];
        assert_eq!(t["s"], Value::Str("x # not a comment".into()));
        assert_eq!(t["n"], Value::Num(1000.5));
        assert_eq!(t["d"], Value::Str("2026-12-01".into()));
        assert_eq!(t["t"], Value::Bool(true));
        assert_eq!(t["l"], Value::Str("lit".into()));
        assert_eq!(doc.arrays["m"].len(), 2);
        assert_eq!(doc.arrays["m"][1]["k"], Value::Str("2".into()));
    }

    #[test]
    fn what_it_does_not_read_is_an_error_with_the_line() {
        for (text, line) in [
            ("a = [1, 2]", 1),
            ("\n\na = { b = 1 }", 3),
            ("a = \"\"\"x\"\"\"", 1),
            ("a.b = 1", 1),
            ("a = inf", 1),
            ("[t]\n[t]", 2),
            ("a = 1\na = 2", 2),
            ("a = \"open", 1),
            ("[bad name]", 1),
            ("just words", 1),
        ] {
            let error = parse(text).unwrap_err();
            assert!(
                error.starts_with(&format!("line {line}:")),
                "{text}: {error}"
            );
        }
    }
}
