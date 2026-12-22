//! What of the runtime a Starling mod needn't carry: its tests, which a mod never runs.

const TEST: &str = "#[cfg(test)]";

fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

/// The end of the comment, string or character that starts at `at`, or None where code goes on
/// (a lifetime is code). One left open runs to the end of the text.
fn skipped(s: &[u8], at: usize) -> Option<usize> {
    let rest = &s[at..];
    let quoted = |from: usize| {
        let mut i = from;
        while i < s.len() && s[i] != b'"' {
            i += 1 + usize::from(s[i] == b'\\');
        }
        (i + 1).min(s.len())
    };
    if rest.starts_with(b"//") {
        return Some(rest.iter().position(|&c| c == b'\n').map_or(s.len(), |n| at + n));
    }
    if rest.starts_with(b"/*") {
        let (mut depth, mut i) = (1, at + 2);
        while i < s.len() && depth > 0 {
            match &s[i..s.len().min(i + 2)] {
                b"/*" => (depth, i) = (depth + 1, i + 2),
                b"*/" => (depth, i) = (depth - 1, i + 2),
                _ => i += 1,
            }
        }
        return Some(i);
    }
    match rest[0] {
        b'"' => Some(quoted(at + 1)),
        // `r"..."`, `br#"..."#`, `cr"..."`: no escapes, closed by as many `#`.
        b'r' | b'b' | b'c' if at == 0 || !word(s[at - 1]) => {
            let letters = usize::from(rest[0] != b'r') + usize::from(rest[0] == b'r' || rest.get(1) == Some(&b'r'));
            let raw = rest[letters - 1] == b'r';
            let hashes = rest[letters..].iter().take_while(|&&c| c == b'#').count();
            match rest.get(letters + hashes) {
                Some(b'"') if raw => {
                    let close: Vec<u8> = std::iter::once(b'"').chain(std::iter::repeat_n(b'#', hashes)).collect();
                    let from = at + letters + hashes + 1;
                    Some(s[from..].windows(close.len()).position(|w| w == close).map_or(s.len(), |n| from + n + close.len()))
                }
                Some(b'"') if hashes == 0 => Some(quoted(at + letters + 1)),
                _ => None,
            }
        }
        // `'a'`, `'\''`, `'é'`; a lifetime has no second quote after one character.
        b'\'' => match rest.get(1)? {
            b'\\' => rest[3..].iter().position(|&c| c == b'\'').map(|n| at + 3 + n + 1),
            &c => {
                let len = match c {
                    0xF0.. => 4,
                    0xE0.. => 3,
                    0xC0.. => 2,
                    _ => 1,
                };
                (rest.get(1 + len) == Some(&b'\'')).then_some(at + len + 2)
            }
        },
        _ => None,
    }
}

/// The end of the bracket group that opens at `at`.
fn group(s: &[u8], at: usize) -> Option<usize> {
    let (mut depth, mut i) = (0usize, at);
    while i < s.len() {
        if let Some(end) = skipped(s, i) {
            i = end;
            continue;
        }
        match s[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Past the spaces and comments at `at`.
fn blank(s: &[u8], mut i: usize) -> usize {
    while i < s.len() {
        if s[i].is_ascii_whitespace() {
            i += 1;
        } else if s[i..].starts_with(b"//") || s[i..].starts_with(b"/*") {
            i = skipped(s, i).unwrap_or(s.len());
        } else {
            break;
        }
    }
    i
}

/// The end of the item that starts at `at`, after its other attributes. None for what isn't an
/// item (a statement, a field, a match arm), which stays: the compiler leaves it out itself.
fn item_end(s: &[u8], at: usize) -> Option<usize> {
    let mut i = blank(s, at);
    while s[i..].starts_with(b"#[") {
        i = blank(s, group(s, i + 1)?);
    }
    let mut body = None;
    while i < s.len() {
        if let Some(end) = skipped(s, i) {
            i = end;
            continue;
        }
        match s[i] {
            b';' if body.is_some() => return Some(i + 1),
            b'{' if body == Some(true) => return group(s, i),
            b'(' | b'[' | b'{' => {
                i = group(s, i)?;
                continue;
            }
            b')' | b']' | b'}' => return None,
            c if word(c) => {
                let end = i + s[i..].iter().take_while(|&&c| word(c)).count();
                if body.is_none() {
                    body = match &s[i..end] {
                        b"mod" | b"fn" | b"impl" | b"struct" | b"enum" | b"trait" => Some(true),
                        b"use" | b"static" | b"type" => Some(false),
                        // `const fn` is a function yet.
                        b"const" if !s[blank(s, end)..].starts_with(b"fn") && !s[blank(s, end)..].starts_with(b"unsafe") => Some(false),
                        b"const" | b"pub" | b"unsafe" | b"async" | b"extern" => None,
                        _ => return None,
                    };
                }
                i = end;
                continue;
            }
            _ if body.is_none() && !s[i].is_ascii_whitespace() => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

/// Where the documentation and attributes right above the line of `at` begin, not before `floor`:
/// what would be left documenting the next item.
fn documented(text: &str, at: usize, floor: usize) -> usize {
    let mut start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    if !text[start..at].trim().is_empty() {
        return at;
    }
    while start > floor {
        let above = text[..start - 1].rfind('\n').map_or(0, |n| n + 1);
        let line = text[above..start].trim();
        let own = line.starts_with("///") && !line.starts_with("////") || line.starts_with("#[") && line.ends_with(']');
        if above < floor || !own {
            break;
        }
        start = above;
    }
    start.max(floor)
}

/// `text` without its `#[cfg(test)]` items.
pub fn without_tests(text: &str) -> String {
    let s = text.as_bytes();
    let (mut out, mut kept, mut i) = (String::with_capacity(text.len()), 0, 0);
    while i < s.len() {
        if let Some(end) = skipped(s, i) {
            i = end;
        } else if s[i..].starts_with(TEST.as_bytes())
            && let Some(end) = item_end(s, i + TEST.len())
        {
            out.push_str(&text[kept..documented(text, i, kept)]);
            // Its line's end goes with it.
            let line = text[end..].find('\n').map_or(text.len(), |n| end + n + 1);
            kept = if text[end..line].trim().is_empty() { line } else { end };
            i = kept;
        } else {
            i += 1;
        }
    }
    out.push_str(&text[kept..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_go_and_all_else_stays() {
        let kept = r##"//! Root.
const A: &str = "#[cfg(test)] mod x { \" }";
const B: &str = r#"#[cfg(test)] mod y { " }"#;
// #[cfg(test)] mod z {}
/* /* #[cfg(test)] */ mod z {} */
fn a<'a>(c: char, s: &'a str) -> bool { c == '"' || c == '\'' || c == '{' || c == 'é' || s == "é" }
"##;
        let gone = r##"/// Doc of the tests.
#[cfg(test)]
#[allow(dead_code)]
mod tests {
    const C: &[char] = &['}', '\'', '\u{7d}', '"'];
    const D: &str = r"}\"; /* } */ // }
    fn f<'x>(v: &'x [u8; 2]) -> &'x u8 { let _ = b"}\""; let _ = br#"}"#; &v[0] }
}
"##;
        let loose = "    #[cfg(test)]\n    pub(crate) fn began(&self) -> [u32; 2] {\n        [0; 2]\n    }\n#[cfg(test)]\nuse a::{b, c};\n#[cfg(test)]\nconst fn d() {}\n#[cfg(test)]\nconst E: [u8; 1] = { [1] };\n#[cfg(test)]\nmod own;\n";
        let after = "/// Doc of `g`.\nfn g() {}\n";
        assert_eq!(without_tests(&format!("{kept}{gone}{loose}{after}")), format!("{kept}{after}"));
        // Not an item: left to the compiler.
        let field = "struct S {\n    #[cfg(test)]\n    a: u8,\n    b: u8,\n}\n";
        assert_eq!(without_tests(field), field);
        assert_eq!(without_tests(kept), kept);
    }

    /// Every file of the runtime and its mapping still is Rust with its tests gone, and none is left.
    #[test]
    fn the_runtimes_own_files_lose_their_tests_alone() {
        for dir in ["../sunrise-compat/src", "../sunrise-compat-core/src"] {
            for e in std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "rs")) {
                let text = std::fs::read_to_string(e.path()).unwrap();
                let slim = without_tests(&text);
                assert!(!slim.contains("\nmod tests {"), "{}", e.path().display());
                // Brackets close outside comments, strings and characters.
                let (s, mut i, mut depth) = (slim.as_bytes(), 0, 0i64);
                while i < s.len() {
                    if let Some(end) = skipped(s, i) {
                        i = end;
                        continue;
                    }
                    depth += i64::from(matches!(s[i], b'{' | b'(' | b'[')) - i64::from(matches!(s[i], b'}' | b')' | b']'));
                    assert!(depth >= 0, "{}", e.path().display());
                    i += 1;
                }
                assert_eq!(depth, 0, "{}", e.path().display());
            }
        }
    }
}
