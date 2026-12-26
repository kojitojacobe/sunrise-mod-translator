//! Per-mod pruning of the generated compatibility data tables of a Starling output.
//!
//! The mapping crate carries two large generated tables in every mod: `game_classes.rs` (the
//! game's and loader's classes with their parents and declared methods) and `vanilla_records.rs`
//! (vanilla records, data classes, enums and factories). Most mods use a small part of them.
//! After the Starling output is written, [`prune`] rewrites the two files keeping only entries
//! reachable from the class names the generated sources name (as string literals), plus their
//! type closure, preserving sorted order and the aligned arrays.
//!
//! It fails closed: if the sources show reflection or dynamic include macros, if a lexing or
//! table format surprise appears, the affected table is left whole.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

const GAME_TABLE_REL: &str = "crates/mapping/src/game_classes.rs";
const RECORDS_TABLE_REL: &str = "crates/mapping/src/vanilla_records.rs";

/// What scanning one generated Rust source file found.
#[derive(Debug, Default, PartialEq, Eq)]
struct SourceScan {
    /// The decoded contents of every string literal in the file (not comments or char literals).
    literals: Vec<String>,
    /// The code with comments and string literals blanked out, for marker and macro checks.
    code: String,
}

fn is_word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

fn hex_digit(c: u8) -> Option<u32> {
    match c {
        b'0'..=b'9' => Some(u32::from(c - b'0')),
        b'a'..=b'f' => Some(u32::from(c - b'a') + 10),
        b'A'..=b'F' => Some(u32::from(c - b'A') + 10),
        _ => None,
    }
}

/// Decodes the escape at `at` (which points at the backslash), returning the character and the
/// index just after it.
fn parse_escape(source: &str, at: usize) -> Result<(char, usize), String> {
    let b = source.as_bytes();
    let Some(&kind) = b.get(at + 1) else {
        return Err("escape at end of file".into());
    };
    let simple = match kind {
        b'n' => Some('\n'),
        b'r' => Some('\r'),
        b't' => Some('\t'),
        b'\\' => Some('\\'),
        b'\'' => Some('\''),
        b'"' => Some('"'),
        b'0' => Some('\0'),
        _ => None,
    };
    if let Some(c) = simple {
        return Ok((c, at + 2));
    }
    match kind {
        b'x' => {
            let (Some(a), Some(c)) = (b.get(at + 2).copied().and_then(hex_digit), b.get(at + 3).copied().and_then(hex_digit)) else {
                return Err(format!("bad \\x escape at {at}"));
            };
            Ok((char::from((a << 4 | c) as u8), at + 4))
        }
        b'u' => {
            if b.get(at + 2) != Some(&b'{') {
                return Err(format!("bad \\u escape at {at}"));
            }
            let Some(close) = source[at + 3..].find('}').map(|off| at + 3 + off) else {
                return Err(format!("unterminated \\u escape at {at}"));
            };
            let digits = &source[at + 3..close];
            if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|c| hex_digit(c).is_some()) {
                return Err(format!("bad \\u escape at {at}"));
            }
            let value = u32::from_str_radix(digits, 16).map_err(|_| format!("bad \\u escape at {at}"))?;
            let c = char::from_u32(value).ok_or_else(|| format!("bad \\u scalar at {at}"))?;
            Ok((c, close + 1))
        }
        _ => Err(format!("unsupported escape at {at}")),
    }
}

/// If a raw string (`r"..."`, `r#"..."#`, `br...`, `cr...`) starts at `at`, its decoded content
/// and the index after it.
fn raw_string_at(source: &str, at: usize) -> Result<Option<(String, usize)>, String> {
    let b = source.as_bytes();
    if b.get(at) != Some(&b'r') && !(matches!(b.get(at), Some(b'b' | b'c')) && b.get(at + 1) == Some(&b'r')) {
        return Ok(None);
    }
    let prefix = if b[at] == b'r' { 1 } else { 2 };
    let mut j = at + prefix;
    let mut hashes = 0usize;
    while b.get(j) == Some(&b'#') {
        hashes += 1;
        j += 1;
    }
    if b.get(j) != Some(&b'"') {
        return Ok(None);
    }
    let content_start = j + 1;
    let close = format!("\"{}", "#".repeat(hashes));
    let Some(offset) = source[content_start..].find(&close) else {
        return Err(format!("unterminated raw string at {at}"));
    };
    let end = content_start + offset + close.len();
    Ok(Some((source[content_start..content_start + offset].to_owned(), end)))
}

/// A normal (non-raw) string literal at `at`, including its optional `b`/`c` prefix.
fn normal_string_at(source: &str, at: usize) -> Result<Option<(String, usize)>, String> {
    let b = source.as_bytes();
    let quote = if b.get(at) == Some(&b'"') {
        at
    } else if matches!(b.get(at), Some(b'b' | b'c')) && b.get(at + 1) == Some(&b'"') {
        at + 1
    } else {
        return Ok(None);
    };
    if quote != at && at > 0 && is_word_byte(b[at - 1]) {
        return Ok(None);
    }
    let mut out = String::new();
    let mut j = quote + 1;
    while j < b.len() {
        match b[j] {
            b'"' => return Ok(Some((out, j + 1))),
            b'\\' => {
                if b.get(j + 1) == Some(&b'\n') || (b.get(j + 1) == Some(&b'\r') && b.get(j + 2) == Some(&b'\n')) {
                    j += if b[j + 1] == b'\r' { 3 } else { 2 };
                    while j < b.len() && matches!(b[j], b' ' | b'\t' | b'\n' | b'\r') {
                        j += 1;
                    }
                } else {
                    let (c, next) = parse_escape(source, j)?;
                    out.push(c);
                    j = next;
                }
            }
            _ => {
                let c = source[j..].chars().next().ok_or_else(|| format!("bad character at {j}"))?;
                out.push(c);
                j += c.len_utf8();
            }
        }
    }
    Err(format!("unterminated string at {at}"))
}

/// The end of a char literal starting at `at`, or `None` for a lifetime (`'a`).
fn char_literal_end(source: &str, at: usize) -> Result<Option<usize>, String> {
    let b = source.as_bytes();
    let Some(&first) = b.get(at + 1) else {
        return Ok(None);
    };
    if first == b'\\' {
        let (_, next) = parse_escape(source, at + 1)?;
        if b.get(next) == Some(&b'\'') {
            return Ok(Some(next + 1));
        }
        return Err(format!("bad char literal at {at}"));
    }
    let c = source[at + 1..].chars().next().ok_or_else(|| format!("bad char at {at}"))?;
    let next = at + 1 + c.len_utf8();
    if b.get(next) == Some(&b'\'') {
        Ok(Some(next + 1))
    } else {
        Ok(None)
    }
}

/// Scans a source file's string literals and code, failing on malformed syntax.
fn scan_source(source: &str) -> Result<SourceScan, String> {
    let b = source.as_bytes();
    let mut literals = Vec::new();
    let mut code = String::with_capacity(source.len());
    let (mut i, mut chunk_start) = (0usize, 0usize);
    while i < b.len() {
        if b[i..].starts_with(b"//") {
            code.push_str(&source[chunk_start..i]);
            let end = source[i..].find('\n').map_or(b.len(), |off| i + off);
            i = end;
            chunk_start = end;
            continue;
        }
        if b[i..].starts_with(b"/*") {
            code.push_str(&source[chunk_start..i]);
            let mut depth = 1usize;
            let mut j = i + 2;
            while j < b.len() && depth > 0 {
                if b[j..].starts_with(b"/*") {
                    depth += 1;
                    j += 2;
                } else if b[j..].starts_with(b"*/") {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            if depth != 0 {
                return Err(format!("unterminated block comment at {i}"));
            }
            code.push(' ');
            i = j;
            chunk_start = j;
            continue;
        }
        let boundary = i == 0 || !is_word_byte(b[i - 1]);
        let raw = if boundary { raw_string_at(source, i)? } else { None };
        if let Some((lit, next)) = raw {
            code.push_str(&source[chunk_start..i]);
            code.push_str("\"\"");
            literals.push(lit);
            i = next;
            chunk_start = next;
            continue;
        }
        let normal = if b[i] == b'"' || boundary { normal_string_at(source, i)? } else { None };
        if let Some((lit, next)) = normal {
            code.push_str(&source[chunk_start..i]);
            code.push_str("\"\"");
            literals.push(lit);
            i = next;
            chunk_start = next;
            continue;
        }
        if b[i] == b'\'' {
            if let Some(end) = char_literal_end(source, i)? {
                code.push_str(&source[chunk_start..i]);
                code.push(' ');
                i = end;
                chunk_start = end;
                continue;
            }
        }
        let c = source[i..].chars().next().ok_or_else(|| format!("bad byte at {i}"))?;
        i += c.len_utf8();
    }
    code.push_str(&source[chunk_start..]);
    Ok(SourceScan { literals, code })
}

/// Reflection markers that mean class names may reach the tables without being literals.
const REFLECTION_MARKERS: [&str; 24] = [
    "Class.forName",
    "java/lang/Class.forName",
    "java.lang.Class.forName",
    "java/lang/reflect/",
    "java.lang.reflect.",
    "getDeclaredMethods",
    "getDeclaredFields",
    "getDeclaredConstructors",
    "getDeclaredClasses",
    "getDeclaredMethod",
    "getDeclaredField",
    "getDeclaredConstructor",
    "getMethods",
    "getFields",
    "getConstructors",
    "getCallerClass",
    "newInstance",
    "ClassLoader",
    "classLoader",
    "MethodHandles",
    "Class.getMethods",
    "Class.getFields",
    "Class.getConstructors",
    "Class.newInstance",
];

fn reflection_marker(scan: &SourceScan) -> Option<String> {
    for marker in REFLECTION_MARKERS {
        if scan.code.contains(marker) || scan.literals.iter().any(|lit| lit.contains(marker)) {
            return Some(marker.to_owned());
        }
    }
    None
}

fn has_bang_macro(code: &str, name: &str) -> bool {
    let b = code.as_bytes();
    let mut from = 0;
    while let Some(offset) = code[from..].find(name) {
        let at = from + offset;
        from = at + name.len();
        let before = at == 0 || !is_word_byte(b[at - 1]);
        let after = from == b.len() || !is_word_byte(b[from]);
        if before && after {
            let mut j = from;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if b.get(j) == Some(&b'!') {
                return true;
            }
        }
    }
    false
}

fn include_macro(scan: &SourceScan) -> Option<String> {
    for name in ["include_str", "include_bytes", "include"] {
        if has_bang_macro(&scan.code, name) {
            return Some(name.to_owned());
        }
    }
    None
}

/// A reason not to prune (reflection or an include macro), or `None` when it is safe.
#[cfg(test)]
fn has_uncertainty(scan: &SourceScan) -> Option<String> {
    reflection_marker(scan).or_else(|| include_macro(scan))
}

/// Calls `f` for every internal class name candidate in `text`: runs of path characters with a
/// `/`, including owners before a `.` and `Lfoo/Bar;` / `[Lfoo/Bar;` descriptors (the `L` is
/// stripped as well).
fn visit_internal_names(text: &str, mut f: impl FnMut(&str)) {
    let b = text.as_bytes();
    let allowed = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$' | b'/');
    let mut i = 0usize;
    while i < b.len() {
        if !allowed(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && allowed(b[i]) {
            i += 1;
        }
        let token = &text[start..i];
        if !token.contains('/') {
            continue;
        }
        f(token);
        if let Some(rest) = token.strip_prefix('L')
            && rest.contains('/')
        {
            f(rest);
        }
    }
}

/// The class names named by a set of decoded string literals: plain internal names, owners and
/// descriptors (`L...;`, `[L...;`, generic signatures).
fn referenced_names(literals: &[String]) -> HashSet<String> {
    let mut names = HashSet::new();
    for lit in literals {
        visit_internal_names(lit, |name| {
            names.insert(name.to_owned());
        });
    }
    names
}

fn split_eol(line: &str) -> (&str, &str) {
    if let Some(body) = line.strip_suffix("\r\n") {
        (body, "\r\n")
    } else if let Some(body) = line.strip_suffix('\n') {
        (body, "\n")
    } else {
        (line, "")
    }
}

struct Block {
    decl_idx: usize,
    end_idx: usize,
    count: usize,
    prefix: &'static str,
    suffix: &'static str,
}

impl Block {
    fn entries(&self) -> std::ops::Range<usize> {
        self.decl_idx + 1..self.end_idx
    }
}

fn find_block(lines: &[&str], prefix: &'static str, suffix: &'static str) -> Result<Block, String> {
    let mut found = None;
    for (idx, line) in lines.iter().enumerate() {
        let (body, _) = split_eol(line);
        if body.starts_with(prefix) {
            if found.is_some() {
                return Err(format!("duplicate table declaration {prefix:?}"));
            }
            let rest = &body[prefix.len()..];
            let Some(number) = rest.strip_suffix(suffix) else {
                return Err(format!("malformed table header: {body:?}"));
            };
            if number.is_empty() || !number.bytes().all(|c| c.is_ascii_digit()) {
                return Err(format!("malformed table length: {body:?}"));
            }
            let count = number.parse::<usize>().map_err(|_| format!("bad table length: {body:?}"))?;
            found = Some((idx, count));
        }
    }
    let (decl_idx, count) = found.ok_or_else(|| format!("missing table declaration {prefix:?}"))?;
    let end_idx = (decl_idx + 1..lines.len())
        .find(|&idx| split_eol(lines[idx]).0.trim() == "];")
        .ok_or_else(|| format!("unterminated table {prefix:?}"))?;
    if end_idx - decl_idx - 1 != count {
        return Err(format!("table {prefix:?}: header says {count} rows, found {}", end_idx - decl_idx - 1));
    }
    Ok(Block { decl_idx, end_idx, count, prefix, suffix })
}

fn parse_quoted(s: &str, at: usize) -> Result<(String, usize), String> {
    let b = s.as_bytes();
    if b.get(at) != Some(&b'"') {
        return Err(format!("expected string at {at} in {s:?}"));
    }
    let mut out = String::new();
    let mut j = at + 1;
    while j < b.len() {
        match b[j] {
            b'"' => return Ok((out, j + 1)),
            b'\\' => {
                let (c, next) = parse_escape(s, j)?;
                out.push(c);
                j = next;
            }
            _ => {
                let c = s[j..].chars().next().ok_or_else(|| format!("bad character in {s:?}"))?;
                out.push(c);
                j += c.len_utf8();
            }
        }
    }
    Err(format!("unterminated string in {s:?}"))
}

fn entry_body<'a>(line: &'a str, what: &str) -> Result<&'a str, String> {
    let (body, _) = split_eol(line);
    body.strip_prefix("    ").ok_or_else(|| format!("{what} entry lacks indentation: {line:?}"))
}

fn parse_class_entry(line: &str) -> Result<(String, String, Vec<String>), String> {
    let s = entry_body(line, "class")?;
    if !s.starts_with('(') {
        return Err(format!("malformed class entry: {line:?}"));
    }
    let (name, mut p) = parse_quoted(s, 1)?;
    if !s[p..].starts_with(", \"") {
        return Err(format!("malformed class superclass: {line:?}"));
    }
    let (super_name, p2) = parse_quoted(s, p + 2)?;
    p = p2;
    if !s[p..].starts_with(", &[") {
        return Err(format!("malformed class interfaces: {line:?}"));
    }
    p += 4;
    let mut interfaces = Vec::new();
    if s[p..].starts_with(']') {
        p += 1;
    } else {
        loop {
            let (iface, next) = parse_quoted(s, p)?;
            interfaces.push(iface);
            p = next;
            if s[p..].starts_with(", ") {
                p += 2;
            } else if s[p..].starts_with(']') {
                p += 1;
                break;
            } else {
                return Err(format!("malformed class interface list: {line:?}"));
            }
        }
    }
    if &s[p..] != ")," {
        return Err(format!("malformed class entry ending: {line:?}"));
    }
    Ok((name, super_name, interfaces))
}

fn validate_declared_entry(line: &str) -> Result<(), String> {
    let s = entry_body(line, "declared")?;
    let Some(inner) = s.strip_prefix("&[").and_then(|rest| rest.strip_suffix("],")) else {
        return Err(format!("malformed declared entry: {line:?}"));
    };
    if inner.is_empty() {
        return Ok(());
    }
    for number in inner.split(", ") {
        if number.is_empty() || !number.bytes().all(|c| c.is_ascii_digit()) {
            return Err(format!("malformed declared number: {line:?}"));
        }
        number.parse::<u32>().map_err(|_| format!("bad declared number: {line:?}"))?;
    }
    Ok(())
}

fn parse_pair_entry(line: &str, what: &str) -> Result<(String, String), String> {
    let s = entry_body(line, what)?;
    if !s.starts_with('(') {
        return Err(format!("malformed {what} entry: {line:?}"));
    }
    let (name, p) = parse_quoted(s, 1)?;
    if !s[p..].starts_with(", \"") {
        return Err(format!("malformed {what} value: {line:?}"));
    }
    let (value, p2) = parse_quoted(s, p + 2)?;
    if &s[p2..] != ")," {
        return Err(format!("malformed {what} entry ending: {line:?}"));
    }
    Ok((name, value))
}

fn parse_name_entry(line: &str, what: &str) -> Result<String, String> {
    let s = entry_body(line, what)?;
    let (name, p) = parse_quoted(s, 0)?;
    if &s[p..] != "," {
        return Err(format!("malformed {what} entry: {line:?}"));
    }
    Ok(name)
}

fn sorted_unique<'a>(names: impl Iterator<Item = &'a str>, what: &str) -> Result<(), String> {
    let mut previous: Option<&str> = None;
    for name in names {
        if let Some(last) = previous
            && last >= name
        {
            return Err(format!("{what} is not strictly sorted at {name:?}"));
        }
        previous = Some(name);
    }
    Ok(())
}

struct GameRow {
    name: String,
    super_name: String,
    interfaces: Vec<String>,
}

/// Rewrites a `game_classes.rs` keeping the referenced classes and their ancestor closure, with
/// `DECLARED` kept aligned. Returns `Err` on any format surprise (caller leaves the file whole).
fn prune_game_classes(text: &str, referenced: &HashSet<String>) -> Result<String, String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let classes = find_block(
        &lines,
        "pub(crate) static CLASSES: [(&str, &str, &[&str]); ",
        "] = [",
    )?;
    let declared = find_block(&lines, "pub(crate) static DECLARED: [&[u32]; ", "] = [")?;
    if classes.count != declared.count {
        return Err("CLASSES and DECLARED lengths differ".into());
    }
    let mut rows = Vec::with_capacity(classes.count);
    for idx in classes.entries() {
        let (name, super_name, interfaces) = parse_class_entry(lines[idx])?;
        rows.push(GameRow { name, super_name, interfaces });
    }
    sorted_unique(rows.iter().map(|row| row.name.as_str()), "CLASSES")?;
    for idx in declared.entries() {
        validate_declared_entry(lines[idx])?;
    }

    let by_name: HashMap<&str, usize> = rows.iter().enumerate().map(|(i, row)| (row.name.as_str(), i)).collect();
    let mut keep = HashSet::new();
    let mut queue: Vec<String> = referenced.iter().cloned().collect();
    while let Some(name) = queue.pop() {
        if !keep.insert(name.clone()) {
            continue;
        }
        if let Some(&idx) = by_name.get(name.as_str()) {
            let row = &rows[idx];
            if !row.super_name.is_empty() {
                queue.push(row.super_name.clone());
            }
            queue.extend(row.interfaces.iter().cloned());
        }
    }
    let kept_rows: Vec<bool> = rows.iter().map(|row| keep.contains(&row.name)).collect();
    Ok(render_blocks(&lines, &[(&classes, kept_rows.clone()), (&declared, kept_rows)])?)
}

fn render_blocks(lines: &[&str], blocks: &[(&Block, Vec<bool>)]) -> Result<String, String> {
    let mut decl_at: HashMap<usize, (&Block, &Vec<bool>)> = HashMap::new();
    let mut keep_at: HashMap<usize, bool> = HashMap::new();
    for (block, keep) in blocks {
        if keep.len() != block.count {
            return Err("table edit length mismatch".into());
        }
        if decl_at.insert(block.decl_idx, (block, keep)).is_some() {
            return Err("overlapping table declarations".into());
        }
        for (offset, &kept) in keep.iter().enumerate() {
            if keep_at.insert(block.decl_idx + 1 + offset, kept).is_some() {
                return Err("overlapping table rows".into());
            }
        }
    }
    let mut out = String::with_capacity(lines.iter().map(|line| line.len()).sum());
    for (idx, line) in lines.iter().enumerate() {
        if let Some((block, keep)) = decl_at.get(&idx) {
            let (body, eol) = split_eol(line);
            if !body.starts_with(block.prefix) || !body.ends_with(block.suffix) {
                return Err(format!("table declaration changed: {body:?}"));
            }
            let count = keep.iter().filter(|&&kept| kept).count();
            out.push_str(block.prefix);
            out.push_str(&count.to_string());
            out.push_str(block.suffix);
            out.push_str(eol);
        } else if let Some(&kept) = keep_at.get(&idx) {
            if kept {
                out.push_str(line);
            }
        } else {
            out.push_str(line);
        }
    }
    Ok(out)
}

struct VanillaTables<'a> {
    lines: Vec<&'a str>,
    records_block: Block,
    records: Vec<(String, String)>,
    data_block: Block,
    data_classes: Vec<(String, String)>,
    enums_block: Block,
    enums: Vec<String>,
    factories_block: Block,
    factories: Vec<(String, String)>,
    constants_block: Block,
    enum_constants: Vec<(String, String)>,
}

impl<'a> VanillaTables<'a> {
    fn parse(text: &'a str) -> Result<Self, String> {
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let records_block = find_block(&lines, "pub(crate) const RECORDS: [(&str, &str); ", "] = [")?;
        let data_block = find_block(&lines, "pub(crate) const DATA_CLASSES: [(&str, &str); ", "] = [")?;
        let enums_block = find_block(&lines, "pub(crate) const ENUMS: [&str; ", "] = [")?;
        let factories_block = find_block(&lines, "pub(crate) const FACTORIES: [(&str, &str); ", "] = [")?;
        let constants_block = find_block(&lines, "pub(crate) const ENUM_CONSTANTS: [(&str, &str); ", "] = [")?;
        let mut records = Vec::with_capacity(records_block.count);
        for idx in records_block.entries() {
            records.push(parse_pair_entry(lines[idx], "RECORDS")?);
        }
        let mut data_classes = Vec::with_capacity(data_block.count);
        for idx in data_block.entries() {
            data_classes.push(parse_pair_entry(lines[idx], "DATA_CLASSES")?);
        }
        let mut enums = Vec::with_capacity(enums_block.count);
        for idx in enums_block.entries() {
            enums.push(parse_name_entry(lines[idx], "ENUMS")?);
        }
        let mut factories = Vec::with_capacity(factories_block.count);
        for idx in factories_block.entries() {
            factories.push(parse_pair_entry(lines[idx], "FACTORIES")?);
        }
        let mut enum_constants = Vec::with_capacity(constants_block.count);
        for idx in constants_block.entries() {
            enum_constants.push(parse_pair_entry(lines[idx], "ENUM_CONSTANTS")?);
        }
        sorted_unique(records.iter().map(|(name, _)| name.as_str()), "RECORDS")?;
        sorted_unique(data_classes.iter().map(|(name, _)| name.as_str()), "DATA_CLASSES")?;
        sorted_unique(enums.iter().map(String::as_str), "ENUMS")?;
        sorted_unique(factories.iter().map(|(name, _)| name.as_str()), "FACTORIES")?;
        sorted_unique(enum_constants.iter().map(|(name, _)| name.as_str()), "ENUM_CONSTANTS")?;
        Ok(Self {
            lines,
            records_block,
            records,
            data_block,
            data_classes,
            enums_block,
            enums,
            factories_block,
            factories,
            constants_block,
            enum_constants,
        })
    }

    fn closure(&self, referenced: &HashSet<String>) -> HashSet<String> {
        let record_values: HashMap<&str, &str> = self.records.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        let data_values: HashMap<&str, &str> = self.data_classes.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        let factory_values: HashMap<&str, &str> = self.factories.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        let mut keep = HashSet::new();
        let mut visited = HashSet::new();
        let mut queue: Vec<String> = referenced.iter().cloned().collect();
        while let Some(name) = queue.pop() {
            if !visited.insert(name.clone()) {
                continue;
            }
            keep.insert(name.clone());
            for table in [&record_values, &data_values, &factory_values] {
                if let Some(value) = table.get(name.as_str()) {
                    visit_internal_names(value, |found| queue.push(found.to_owned()));
                }
            }
        }
        keep
    }

    fn render(&self, keep: &HashSet<String>) -> Result<String, String> {
        let records_keep: Vec<bool> = self.records.iter().map(|(name, _)| keep.contains(name)).collect();
        let data_keep: Vec<bool> = self.data_classes.iter().map(|(name, _)| keep.contains(name)).collect();
        let enums_keep: Vec<bool> = self.enums.iter().map(|name| keep.contains(name)).collect();
        let factories_keep: Vec<bool> = self.factories.iter().map(|(name, _)| keep.contains(name)).collect();
        let constants_keep: Vec<bool> = self.enum_constants.iter().map(|(name, _)| keep.contains(name)).collect();
        render_blocks(
            &self.lines,
            &[
                (&self.records_block, records_keep),
                (&self.data_block, data_keep),
                (&self.enums_block, enums_keep),
                (&self.factories_block, factories_keep),
                (&self.constants_block, constants_keep),
            ],
        )
    }
}

fn prune_vanilla_records_inner(text: &str, referenced: &HashSet<String>) -> Result<(String, HashSet<String>), String> {
    let tables = VanillaTables::parse(text)?;
    let keep = tables.closure(referenced);
    let rendered = tables.render(&keep)?;
    Ok((rendered, keep))
}

/// Rewrites a `vanilla_records.rs` keeping rows reachable from the referenced names, including
/// descriptor types of kept records, data classes and factories.
#[cfg(test)]
fn prune_vanilla_records(text: &str, referenced: &HashSet<String>) -> Result<String, String> {
    prune_vanilla_records_inner(text, referenced).map(|(text, _)| text)
}

fn is_generic_layer(rel: &str) -> bool {
    rel.starts_with("crates/mapping/") || rel.starts_with("crates/runtime/")
}

fn collect_sources(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let child_rel = if rel.is_empty() { name.to_owned() } else { format!("{rel}/{name}") };
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.is_dir() {
            if rel.is_empty() && matches!(name, "vendor" | "target" | ".sunrise" | ".cargo" | ".git") {
                continue;
            }
            if rel.is_empty() && name == "page" {
                continue;
            }
            collect_sources(&path, &child_rel, out)?;
        } else if meta.is_file() && name.ends_with(".rs") {
            if child_rel == GAME_TABLE_REL || child_rel == RECORDS_TABLE_REL {
                continue;
            }
            out.push((child_rel, path));
        }
    }
    Ok(())
}

fn read_optional(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Prunes the generated tables under the Starling output folder `out`, if present.
pub(crate) fn prune(out: &Path) -> Result<(), String> {
    if !out.is_dir() {
        return Ok(());
    }
    let mut files = Vec::new();
    collect_sources(out, "", &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    if files.is_empty() {
        return Ok(());
    }
    let mut literals = Vec::new();
    for (rel, path) in &files {
        let source = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let scan = match scan_source(&source) {
            Ok(scan) => scan,
            Err(_) => return Ok(()),
        };
        if include_macro(&scan).is_some() {
            return Ok(());
        }
        if !is_generic_layer(rel) && reflection_marker(&scan).is_some() {
            return Ok(());
        }
        literals.extend(scan.literals);
    }
    let referenced = referenced_names(&literals);
    if referenced.is_empty() {
        return Ok(());
    }
    let game_path = out.join(GAME_TABLE_REL);
    let records_path = out.join(RECORDS_TABLE_REL);
    let game_text = read_optional(&game_path)?;
    let records_text = read_optional(&records_path)?;
    let mut expanded = referenced.clone();
    let mut pruned_records = None;
    if let Some(text) = &records_text {
        if let Ok((rendered, keep)) = prune_vanilla_records_inner(text, &referenced) {
            expanded = keep;
            if rendered != *text {
                pruned_records = Some(rendered);
            }
        }
    }
    let mut pruned_game = None;
    if let Some(text) = &game_text {
        if let Ok(rendered) = prune_game_classes(text, &expanded)
            && rendered != *text
        {
            pruned_game = Some(rendered);
        }
    }
    if let Some(rendered) = pruned_records {
        fs::write(&records_path, rendered).map_err(|e| format!("{}: {e}", records_path.display()))?;
    }
    if let Some(rendered) = pruned_game {
        fs::write(&game_path, rendered).map_err(|e| format!("{}: {e}", game_path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const GAME_TABLE: &str = r####"//! Generated table for tests.
/// Each class: its superclass and interfaces.
pub(crate) static CLASSES: [(&str, &str, &[&str]); 6] = [
    ("app/A", "app/Base", &["app/Iface"]),
    ("app/Base", "", &["app/IParent"]),
    ("app/Drop", "app/Gone", &[]),
    ("app/Gone", "", &[]),
    ("app/IParent", "", &[]),
    ("app/Iface", "", &[]),
];

/// Declared methods.
pub(crate) static DECLARED: [&[u32]; 6] = [
    &[1, 2],
    &[3],
    &[4],
    &[5],
    &[6],
    &[7],
];
"####;

    const RECORDS_TABLE: &str = r####"//! Generated records table for tests.
pub(crate) const RECORDS: [(&str, &str); 3] = [
    ("app/RecA", "data:Lapp/DataA;,child:Lapp/RecB;,kind:Lapp/Kind;"),
    ("app/RecB", "flag:Z"),
    ("app/Unused", "x:I"),
];

pub(crate) const DATA_CLASSES: [(&str, &str); 2] = [
    ("app/DataA", "i(Lapp/RecB;)V=child|o"),
    ("app/UnusedData", "i(I)V=x|o"),
];

pub(crate) const ENUMS: [&str; 2] = [
    "app/Kind",
    "app/UnusedEnum",
];

pub(crate) const FACTORIES: [(&str, &str); 2] = [
    ("app/RecB", "of(Lapp/DataA;)Lapp/RecB;=(Lapp/DataA;)V"),
    ("app/UnusedFactory", "of()Lapp/UnusedFactory;=()V"),
];

pub(crate) const ENUM_CONSTANTS: [(&str, &str); 2] = [
    ("app/Kind", "ONE,TWO"),
    ("app/UnusedEnum", "NONE"),
];
"####;

    #[test]
    fn literals_are_decoded_without_comments_or_char_literals() {
        let source = r####"//! "net/minecraft/Doc"
/// "net/minecraft/DocLine"
// "net/minecraft/Line"
/* "net/minecraft/Block" /* nested "net/minecraft/Nested" */ */
const A: &str = "net/minecraft/Plain";
const B: &str = "escaped: net/minecraft/Esc\u{61}ped \"q\" \n";
const C: &str = r#"net/minecraft/Raw"#;
const D: &str = br##"net/minecraft/"Quote"RawByte"##;
const E: char = '"';
fn f<'a>(x: &'a str) -> bool { x == "(" && x == "\"" }
"####;
        let scan = scan_source(source).unwrap();
        assert_eq!(
            scan.literals,
            vec![
                "net/minecraft/Plain",
                "escaped: net/minecraft/Escaped \"q\" \n",
                "net/minecraft/Raw",
                "net/minecraft/\"Quote\"RawByte",
                "(",
                "\"",
            ]
        );
        assert!(has_uncertainty(&scan).is_none());
        assert!(scan_source("const A: &str = \"unterminated;").is_err());
        assert!(scan_source("/* unterminated").is_err());
    }

    #[test]
    fn internal_names_descriptors_and_keys_are_referenced() {
        let literals = vec![
            "(Lnet/minecraft/world/phys/Vec3;[Lnet/minecraft/core/BlockPos;)Lnet/minecraft/Foo$Bar;".to_owned(),
            "net/minecraft/core/BlockPos.above.()Lnet/minecraft/core/BlockPos;".to_owned(),
            "java/util/Map<Lnet/minecraft/Foo$Inner;>;".to_owned(),
            "app\\u{2f}A".to_owned(),
        ];
        let names = referenced_names(&literals);
        for expected in [
            "net/minecraft/world/phys/Vec3",
            "net/minecraft/core/BlockPos",
            "net/minecraft/Foo$Bar",
            "net/minecraft/Foo$Inner",
        ] {
            assert!(names.contains(expected), "missing {expected} in {names:?}");
        }
    }

    #[test]
    fn reflection_and_include_macros_are_detected() {
        let by_name = scan_source(
            r#"fn f(rt: &mut Rt) { api::call(rt, "java/lang/Class.forName.(Ljava/lang/String;)Ljava/lang/Class;", &[]); }"#,
        )
        .unwrap();
        assert!(has_uncertainty(&by_name).is_some());

        let declared = scan_source(
            r#"fn f() { let key = "java/lang/Class.getDeclaredMethods.()[Ljava/lang/reflect/Method;"; }"#,
        )
        .unwrap();
        assert!(has_uncertainty(&declared).is_some());

        let include = scan_source(r#"const X: &str = include_str!("other.rs");"#).unwrap();
        assert!(has_uncertainty(&include).is_some());

        let comments = scan_source(
            r####"// Class.forName is only mentioned here
/// `getDeclaredMethods` in a doc comment
const A: &str = "app/Plain";"####,
        )
        .unwrap();
        assert!(has_uncertainty(&comments).is_none());

        let class_literal = scan_source(r#"let v = rt.class_literal("app/Plain");"#).unwrap();
        assert!(has_uncertainty(&class_literal).is_none());
    }

    #[test]
    fn game_classes_keep_ancestor_closure_and_declared_alignment() {
        let referenced: HashSet<String> = ["app/A".to_owned()].into_iter().collect();
        let pruned = prune_game_classes(GAME_TABLE, &referenced).unwrap();
        assert!(pruned.contains("; 4] = [\n"), "{pruned}");
        assert_eq!(pruned.matches("; 4] = [").count(), 2, "{pruned}");
        let kept: Vec<&str> = [
            "app/A",
            "app/Base",
            "app/IParent",
            "app/Iface",
        ]
        .into_iter()
        .collect();
        for name in &kept {
            assert!(pruned.contains(&format!("(\"{name}\",")), "missing {name}: {pruned}");
        }
        assert!(!pruned.contains("app/Drop") && !pruned.contains("app/Gone"), "{pruned}");
        // DECLARED rows stayed with the kept classes: A, Base, IParent, Iface.
        assert!(pruned.ends_with(
            "    &[1, 2],\n    &[3],\n    &[6],\n    &[7],\n];\n"
        ), "{pruned}");
        let positions: Vec<usize> = kept.iter().map(|n| pruned.find(&format!("(\"{n}\",")).unwrap()).collect();
        assert!(positions.windows(2).all(|w| w[0] < w[1]), "{positions:?}");
        assert!(prune_game_classes(&GAME_TABLE.replace("; 6]", "; 5]"), &referenced).is_err());
        assert!(prune_game_classes(
            &GAME_TABLE.replace("(\"app/Iface\"", "(\"app/AAA\""),
            &referenced
        )
        .is_err());
        assert!(prune_game_classes(
            &GAME_TABLE.replace("    &[7],\n", ""),
            &referenced
        )
        .is_err());
    }

    #[test]
    fn vanilla_records_follow_component_and_member_descriptor_closure() {
        let referenced: HashSet<String> = ["app/RecA".to_owned()].into_iter().collect();
        let pruned = prune_vanilla_records(RECORDS_TABLE, &referenced).unwrap();
        assert!(pruned.contains("const RECORDS: [(&str, &str); 2]"), "{pruned}");
        assert!(pruned.contains("const DATA_CLASSES: [(&str, &str); 1]"), "{pruned}");
        assert!(pruned.contains("const ENUMS: [&str; 1]"), "{pruned}");
        assert!(pruned.contains("const FACTORIES: [(&str, &str); 1]"), "{pruned}");
        assert!(pruned.contains("const ENUM_CONSTANTS: [(&str, &str); 1]"), "{pruned}");
        assert!(pruned.contains("(\"app/RecA\","), "{pruned}");
        assert!(pruned.contains("(\"app/RecB\","), "{pruned}");
        assert!(pruned.contains("(\"app/DataA\","), "{pruned}");
        assert!(pruned.contains("\"app/Kind\","), "{pruned}");
        assert!(pruned.contains("(\"app/Kind\", \"ONE,TWO\")"), "{pruned}");
        assert!(pruned.contains("(\"app/RecB\", \"of("), "{pruned}");
        for gone in [
            "app/Unused",
            "app/UnusedData",
            "app/UnusedEnum",
            "app/UnusedFactory",
        ] {
            assert!(!pruned.contains(gone), "{gone} stayed: {pruned}");
        }
        // Order is preserved.
        assert!(pruned.find("app/RecA").unwrap() < pruned.find("app/RecB").unwrap());
        assert!(!pruned.contains("app/Unused"));
    }

    #[test]
    fn data_class_descriptors_add_records_to_the_closure() {
        let referenced: HashSet<String> = ["app/DataA".to_owned()].into_iter().collect();
        let pruned = prune_vanilla_records(RECORDS_TABLE, &referenced).unwrap();
        assert!(pruned.contains("(\"app/DataA\", \"i(Lapp/RecB;)V=child|o\")"), "{pruned}");
        assert!(pruned.contains("(\"app/RecB\", \"flag:Z\")"), "{pruned}");
        assert!(!pruned.contains("app/RecA"), "{pruned}");
        assert!(!pruned.contains("app/Unused"));
    }

    #[test]
    fn malformed_vanilla_records_are_rejected_for_fail_closed_handling() {
        let referenced: HashSet<String> = ["app/RecA".to_owned()].into_iter().collect();
        assert!(prune_vanilla_records(&RECORDS_TABLE.replace("; 3]", "; 4]"), &referenced).is_err());
        assert!(prune_vanilla_records(&RECORDS_TABLE.replace("const ENUMS", "const NOT_ENUMS"), &referenced).is_err());
        assert!(prune_vanilla_records(
            &RECORDS_TABLE.replace("    \"app/Kind\",\n    \"app/UnusedEnum\",\n", "    \"app/Kind\",\n    \"app/AKind\",\n"),
            &referenced
        )
        .is_err());
        assert!(prune_vanilla_records(
            &RECORDS_TABLE.replace("    (\"app/DataA\"", "    (\"app/DataA\" \"oops\""),
            &referenced
        )
        .is_err());
    }

    fn put(path: std::path::PathBuf, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn a_starling_output_shrinks_tables_but_keeps_referenced_entries() {
        let dir = std::env::temp_dir().join(format!("javas-tables-starling-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (bundle, out) = (dir.join("bundle"), dir.join("mod"));
        put(bundle.join("mapping/src/game_classes.rs"), GAME_TABLE);
        put(bundle.join("mapping/src/vanilla_records.rs"), RECORDS_TABLE);
        put(bundle.join("mapping/src/lib.rs"), "pub mod game_classes;\npub mod vanilla_records;\n");
        put(
            bundle.join("code-fixture-0/src/lib.rs"),
            "pub fn f(rt: &mut Rt) {\n    let _ = rt.class_literal(\"app/A\");\n    let _ = api::call(rt, \"app/RecA\", &[]);\n}\n",
        );
        put(bundle.join("engine/src/lib.rs"), "pub fn e() {}\n");
        let about = crate::starling::About {
            id: "fixture".into(),
            name: "Fixture".into(),
            version: "1.0".into(),
            license: "MIT".into(),
            authors: String::new(),
        };
        crate::starling::write(&bundle, &out, &about).unwrap();
        let game = fs::read_to_string(out.join("crates/mapping/src/game_classes.rs")).unwrap();
        assert!(game.contains("app/A") && game.contains("app/Base") && game.contains("app/IParent") && game.contains("app/Iface"), "{game}");
        assert!(!game.contains("app/Drop") && !game.contains("app/Gone"), "{game}");
        assert!(game.contains("; 4] = [\n"), "{game}");
        let records = fs::read_to_string(out.join("crates/mapping/src/vanilla_records.rs")).unwrap();
        assert!(records.contains("app/RecA") && records.contains("app/RecB") && records.contains("app/DataA") && records.contains("app/Kind"), "{records}");
        assert!(!records.contains("app/Unused"), "{records}");
        assert!(records.contains("const RECORDS: [(&str, &str); 2]"), "{records}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reflection_keeps_the_generated_tables_whole() {
        let dir = std::env::temp_dir().join(format!("javas-tables-reflection-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        put(dir.join("crates/mapping/src/game_classes.rs"), GAME_TABLE);
        put(dir.join("crates/mapping/src/vanilla_records.rs"), RECORDS_TABLE);
        put(
            dir.join("crates/code-fixture-0/src/lib.rs"),
            "pub fn f(rt: &mut Rt) {\n    let _ = rt.class_literal(\"app/A\");\n    let _ = api::call(rt, \"java/lang/Class.forName.(Ljava/lang/String;)Ljava/lang/Class;\", &[]);\n}\n",
        );
        prune(&dir).unwrap();
        assert_eq!(fs::read_to_string(dir.join("crates/mapping/src/game_classes.rs")).unwrap(), GAME_TABLE);
        assert_eq!(fs::read_to_string(dir.join("crates/mapping/src/vanilla_records.rs")).unwrap(), RECORDS_TABLE);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn malformed_tables_are_left_whole() {
        let dir = std::env::temp_dir().join(format!("javas-tables-malformed-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let broken_game = GAME_TABLE.replace("; 6]", "; 5]");
        let broken_records = RECORDS_TABLE.replace("; 3]", "; 4]");
        put(dir.join("crates/mapping/src/game_classes.rs"), &broken_game);
        put(dir.join("crates/mapping/src/vanilla_records.rs"), &broken_records);
        put(
            dir.join("crates/code-fixture-0/src/lib.rs"),
            "pub fn f(rt: &mut Rt) { let _ = rt.class_literal(\"app/A\"); let _ = api::call(rt, \"app/RecA\", &[]); }\n",
        );
        prune(&dir).unwrap();
        assert_eq!(fs::read_to_string(dir.join("crates/mapping/src/game_classes.rs")).unwrap(), broken_game);
        assert_eq!(fs::read_to_string(dir.join("crates/mapping/src/vanilla_records.rs")).unwrap(), broken_records);
        fs::remove_dir_all(&dir).unwrap();
    }
}
