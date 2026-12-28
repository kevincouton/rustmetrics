//! Lexical, comment-preserving TOML key locator and numeric value rewriter.
//!
//! Pure stdlib: never re-serializes TOML and never uses regex. Only the exact byte
//! span of a target scalar value token is spliced, so comments, inline tables,
//! whitespace, key order, string quoting, and CRLF line endings stay byte-identical.

/// Lexical kind of a TOML value token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Number,
    String,
    Boolean,
    InlineTable,
    Array,
    Other,
}

/// A top-level key assignment (`key = value` or dotted `a.b = value`) inside a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyOccurrence {
    /// Table path containing this key (`""` for root, e.g. `"thresholds"`).
    pub table: String,
    /// Key text relative to `table` (may itself be dotted for dotted keys).
    pub key: String,
    /// Full dotted path (`table.key`, or `key` when `table` is root).
    pub dotted_path: String,
    /// 1-based line number where the key starts.
    pub line: usize,
    /// Byte offset of the first byte of the value token (inclusive).
    pub value_start: usize,
    /// Byte offset just past the last byte of the value token (exclusive).
    pub value_end: usize,
    pub value_kind: ValueKind,
}

/// A `[table]` or `[[table]]` header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionHeader {
    pub path: String,
    /// 1-based line number of the header.
    pub line: usize,
    /// Byte offset of the header's `[`.
    pub start: usize,
    /// Byte offset of the start of the next physical line after the header.
    pub body_start: usize,
}

#[derive(Debug, Default)]
struct ScanResult {
    sections: Vec<SectionHeader>,
    keys: Vec<KeyOccurrence>,
}

fn count_newlines(bytes: &[u8], from: usize, to: usize) -> usize {
    bytes[from..to.min(bytes.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
}

fn advance(bytes: &[u8], pos: &mut usize, line: &mut usize, new_pos: usize) {
    *line += count_newlines(bytes, *pos, new_pos);
    *pos = new_pos;
}

fn next_line_start(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(bytes.len(), |rel| from + rel + 1)
}

fn is_bare_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn skip_spaces(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
        pos += 1;
    }
    pos
}

/// Parses a single quoted or bare key segment starting at `pos` (already space-skipped).
fn parse_key_segment(bytes: &[u8], pos: usize) -> Option<(String, usize)> {
    let ch = *bytes.get(pos)?;
    if ch == b'"' || ch == b'\'' {
        let mut cur = pos + 1;
        let mut out = String::new();
        while cur < bytes.len() && bytes[cur] != b'\n' {
            if bytes[cur] == ch {
                return Some((out, cur + 1));
            }
            if ch == b'"' && bytes[cur] == b'\\' && cur + 1 < bytes.len() {
                out.push(bytes[cur + 1] as char);
                cur += 2;
            } else {
                out.push(bytes[cur] as char);
                cur += 1;
            }
        }
        None
    } else {
        let start = pos;
        let mut cur = pos;
        while cur < bytes.len() && is_bare_char(bytes[cur]) {
            cur += 1;
        }
        if cur == start {
            None
        } else {
            Some((
                String::from_utf8_lossy(&bytes[start..cur]).into_owned(),
                cur,
            ))
        }
    }
}

/// Parses `seg(.seg)*` returning segments and offset right after the last segment.
fn parse_key_segments(bytes: &[u8], start: usize) -> Option<(Vec<String>, usize)> {
    let mut segs = Vec::new();
    let mut pos = start;
    loop {
        pos = skip_spaces(bytes, pos);
        let (seg, next) = parse_key_segment(bytes, pos)?;
        segs.push(seg);
        pos = skip_spaces(bytes, next);
        if bytes.get(pos) == Some(&b'.') {
            pos += 1;
        } else {
            return Some((segs, pos));
        }
    }
}

fn join_dotted(table: &str, rel_key: &str) -> String {
    if table.is_empty() {
        rel_key.to_string()
    } else {
        format!("{table}.{rel_key}")
    }
}

/// Scans a string literal token at `start` (`"` or `'`). Returns `(end, is_basic)`.
fn scan_string(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    let quote = bytes[start];
    let triple = bytes.get(start..start + 3) == Some(&[quote, quote, quote][..]);
    if triple {
        let mut cur = start + 3;
        while cur + 2 < bytes.len() {
            if bytes[cur] == quote && bytes[cur + 1] == quote && bytes[cur + 2] == quote {
                return Some((cur + 3, start));
            }
            cur += if quote == b'"' && bytes[cur] == b'\\' {
                2
            } else {
                1
            };
        }
        Some((bytes.len(), start))
    } else {
        let mut cur = start + 1;
        while cur < bytes.len() && bytes[cur] != b'\n' {
            if bytes[cur] == quote {
                return Some((cur + 1, start));
            }
            cur += if quote == b'"' && bytes[cur] == b'\\' {
                2
            } else {
                1
            };
        }
        Some((cur, start))
    }
}

/// Finds value start after `=` (offset after `=`), scanning value token to its end.
fn scan_value(bytes: &[u8], after_eq: usize, key_line: usize) -> (usize, usize, ValueKind, usize) {
    let start = skip_spaces(bytes, after_eq);
    let Some(&first) = bytes.get(start) else {
        return (start, start, ValueKind::Other, key_line);
    };
    if first == b'"' || first == b'\'' {
        let (end, _) = scan_string(bytes, start).unwrap_or((bytes.len(), start));
        let end_line = key_line + count_newlines(bytes, start, end);
        return (start, end, ValueKind::String, end_line);
    }
    if first == b'{' || first == b'[' {
        let mut stack = vec![if first == b'{' { b'}' } else { b']' }];
        let mut cur = start + 1;
        while cur < bytes.len() && !stack.is_empty() {
            match bytes[cur] {
                b'#' => cur = next_line_start(bytes, cur).max(cur + 1).min(bytes.len()),
                b'"' | b'\'' => {
                    if let Some((end, _)) = scan_string(bytes, cur) {
                        cur = end.max(cur + 1);
                    } else {
                        cur += 1;
                    }
                }
                b'{' => {
                    stack.push(b'}');
                    cur += 1;
                }
                b'[' => {
                    stack.push(b']');
                    cur += 1;
                }
                b'}' | b']' => {
                    if stack.last() == Some(&bytes[cur]) {
                        stack.pop();
                    }
                    cur += 1;
                }
                _ => cur += 1,
            }
        }
        let end_line = key_line + count_newlines(bytes, start, cur);
        let kind = if first == b'{' {
            ValueKind::InlineTable
        } else {
            ValueKind::Array
        };
        return (start, cur, kind, end_line);
    }
    let mut cur = start;
    while cur < bytes.len()
        && !matches!(
            bytes[cur],
            b' ' | b'\t' | b'\r' | b'\n' | b'#' | b',' | b'}' | b']'
        )
    {
        cur += 1;
    }
    let raw = String::from_utf8_lossy(&bytes[start..cur]);
    let kind = if raw == "true" || raw == "false" {
        ValueKind::Boolean
    } else if raw.parse::<f64>().is_ok() {
        ValueKind::Number
    } else {
        ValueKind::Other
    };
    (start, cur, kind, key_line)
}

fn try_parse_header(bytes: &[u8], start: usize, line: usize) -> Option<(SectionHeader, usize)> {
    let array_table = bytes.get(start + 1) == Some(&b'[');
    let inner_start = start + if array_table { 2 } else { 1 };
    let (segs, after_key) = parse_key_segments(bytes, inner_start)?;
    let pos = skip_spaces(bytes, after_key);
    if bytes.get(pos) != Some(&b']') {
        return None;
    }
    let close_len = if array_table {
        if bytes.get(pos + 1) != Some(&b']') {
            return None;
        }
        2
    } else {
        1
    };
    let header_end = pos + close_len;
    let body_start = next_line_start(bytes, header_end);
    let path = segs.join(".");
    Some((
        SectionHeader {
            path,
            line,
            start,
            body_start,
        },
        body_start,
    ))
}

fn scan(text: &str) -> ScanResult {
    let bytes = text.as_bytes();
    let mut out = ScanResult::default();
    let mut current_table = String::new();
    let mut pos = 0;
    let mut line = 1;

    while pos < bytes.len() {
        let stmt_start = skip_spaces(bytes, pos);
        if stmt_start >= bytes.len() {
            break;
        }
        if bytes[stmt_start] == b'\r' || bytes[stmt_start] == b'\n' {
            let next = next_line_start(bytes, stmt_start);
            advance(bytes, &mut pos, &mut line, next);
            continue;
        }
        if bytes[stmt_start] == b'#' {
            let next = next_line_start(bytes, stmt_start);
            advance(bytes, &mut pos, &mut line, next);
            continue;
        }
        if bytes[stmt_start] == b'[' {
            if let Some((header, body_start)) = try_parse_header(bytes, stmt_start, line) {
                current_table = header.path.clone();
                out.sections.push(header);
                advance(bytes, &mut pos, &mut line, body_start);
            } else {
                let next = next_line_start(bytes, stmt_start);
                advance(bytes, &mut pos, &mut line, next);
            }
            continue;
        }
        if let Some((segs, after_key)) = parse_key_segments(bytes, stmt_start) {
            if bytes.get(after_key) == Some(&b'=') {
                let (vstart, vend, kind, _end_line) = scan_value(bytes, after_key + 1, line);
                let key_rel = segs.join(".");
                out.keys.push(KeyOccurrence {
                    dotted_path: join_dotted(&current_table, &key_rel),
                    table: current_table.clone(),
                    key: key_rel,
                    line,
                    value_start: vstart,
                    value_end: vend,
                    value_kind: kind,
                });
                let search_from = if vend > vstart {
                    vend
                } else {
                    (vstart + 1).min(bytes.len())
                };
                let next = next_line_start(bytes, search_from);
                advance(bytes, &mut pos, &mut line, next);
                continue;
            }
        }
        let next = next_line_start(bytes, stmt_start);
        advance(bytes, &mut pos, &mut line, next);
    }
    out
}

/// Returns all `[table]` headers in file order.
pub fn scan_sections(text: &str) -> Vec<SectionHeader> {
    scan(text).sections
}

/// Returns all top-level keys per table (excluding keys inside inline tables, which
/// `find_key_line` searches recursively when resolving inline dotted paths).
pub fn scan_keys(text: &str) -> Vec<KeyOccurrence> {
    scan(text).keys
}

/// Finds an entry inside an inline table span `bytes[start..end]` (`{ ... }`).
/// Returns `(key_pos, value_start, value_end)` absolute byte offsets for the leaf value.
fn find_entry_in_inline_table(
    bytes: &[u8],
    start: usize,
    end: usize,
    segs: &[String],
) -> Option<(usize, usize, usize)> {
    if segs.is_empty() || start >= end || bytes.get(start) != Some(&b'{') {
        return None;
    }
    let limit = end.saturating_sub(1).min(bytes.len());
    let mut pos = start + 1;
    while pos < limit {
        while pos < limit {
            match bytes[pos] {
                b' ' | b'\t' | b'\r' | b'\n' | b',' => pos += 1,
                b'#' => pos = next_line_start(bytes, pos).min(limit),
                _ => break,
            }
        }
        if pos >= limit {
            break;
        }
        let key_pos = pos;
        let (parsed, after_key) = parse_key_segments(bytes, pos)?;
        let eq_pos = skip_spaces(bytes, after_key);
        if eq_pos >= limit || bytes[eq_pos] != b'=' {
            break;
        }
        let (vstart, vend, _, _) = scan_value(bytes, eq_pos + 1, 1);
        if parsed.len() <= segs.len() && parsed[..] == segs[..parsed.len()] {
            if parsed.len() == segs.len() {
                return Some((key_pos, vstart, vend));
            }
            if bytes.get(vstart) == Some(&b'{') {
                if let Some(found) =
                    find_entry_in_inline_table(bytes, vstart, vend, &segs[parsed.len()..])
                {
                    return Some(found);
                }
            }
        }
        pos = vend.max(key_pos + 1).min(limit);
        while pos < limit && bytes[pos] != b',' && bytes[pos] != b'\n' {
            pos += 1;
        }
    }
    None
}

/// Finds the 1-based line of `dotted_path` (e.g. `"thresholds.min_line_coverage"`,
/// `"providers.dead_code.enabled"` whether in `[providers.dead_code]` or inside an
/// inline table `dead_code = { enabled = ... }` under `[providers]`).
pub fn find_key_line(text: &str, dotted_path: &str) -> Option<usize> {
    let res = scan(text);
    if let Some(occ) = res.keys.iter().find(|k| k.dotted_path == dotted_path) {
        return Some(occ.line);
    }
    let segs: Vec<String> = dotted_path.split('.').map(str::to_string).collect();
    // Try matching parent inline tables with remaining subkey segments.
    for split in (1..segs.len()).rev() {
        let parent = segs[..split].join(".");
        let rest = &segs[split..];
        for occ in &res.keys {
            if occ.dotted_path == parent && occ.value_kind == ValueKind::InlineTable {
                if let Some((rel, _, _)) = find_entry_in_inline_table(
                    text.as_bytes(),
                    occ.value_start,
                    occ.value_end,
                    rest,
                ) {
                    let line = 1 + count_newlines(text.as_bytes(), 0, rel);
                    return Some(line);
                }
            }
        }
    }
    None
}

/// Finds the 1-based line of a `[table]` header.
pub fn find_section_line(text: &str, table: &str) -> Option<usize> {
    scan_sections(text)
        .into_iter()
        .find(|s| s.path == table)
        .map(|s| s.line)
}

fn newline_style(text: &str) -> &'static str {
    match text.as_bytes().iter().position(|&b| b == b'\n') {
        Some(nl) if nl > 0 && text.as_bytes()[nl - 1] == b'\r' => "\r\n",
        _ => "\n",
    }
}

/// Computes byte offset to insert a new line at the end of `table`'s body, after the
/// last non-blank line of the section and before the next section header (or EOF).
fn section_insert_offset(text: &str, table: &str) -> Option<usize> {
    let sections = scan_sections(text);
    let idx = sections.iter().position(|s| s.path == table)?;
    let body_start = sections[idx].body_start;
    let body_end = sections.get(idx + 1).map_or(text.len(), |next| next.start);
    let mut insert_at = body_start;
    let mut cursor = body_start;
    while cursor < body_end {
        let line_end = next_line_start(&text.as_bytes()[..body_end], cursor);
        if !text[cursor..line_end].trim().is_empty() {
            insert_at = line_end;
        }
        cursor = line_end;
    }
    Some(insert_at)
}

fn replace_numeric_span(
    text: &str,
    start: usize,
    end: usize,
    value_literal: &str,
    key: &str,
) -> Result<(String, Option<String>), String> {
    let raw = &text[start..end];
    if raw.parse::<f64>().map_or(true, |v| !v.is_finite()) {
        return Err(format!(
            "refusing to update `{key}`: existing value `{raw}` in thresholds is not numeric"
        ));
    }
    let mut out = String::with_capacity(text.len() + value_literal.len());
    out.push_str(&text[..start]);
    out.push_str(value_literal);
    out.push_str(&text[end..]);
    Ok((out, Some(raw.to_string())))
}

/// Inserts a missing key inside a root `thresholds = { ... }` inline table without
/// touching any existing key, comment, or delimiter bytes (only pure inner padding
/// whitespace is normalized when the inline table is empty).
fn insert_into_inline_table(
    text: &str,
    occ: &KeyOccurrence,
    key: &str,
    value_literal: &str,
) -> Result<(String, Option<String>), String> {
    let bytes = text.as_bytes();
    let open = occ.value_start;
    let close = occ.value_end.saturating_sub(1);
    if bytes.get(open) != Some(&b'{') || close <= open || bytes.get(close) != Some(&b'}') {
        return Err(format!(
            "refusing to update `{key}`: malformed inline thresholds table"
        ));
    }
    let mut out = String::with_capacity(text.len() + key.len() + value_literal.len() + 8);
    if text[open + 1..close].trim().is_empty() {
        out.push_str(&text[..open + 1]);
        out.push_str(&format!(" {key} = {value_literal} "));
        out.push_str(&text[close..]);
        return Ok((out, None));
    }
    let mut trim_end = close;
    while trim_end > open + 1 && matches!(bytes[trim_end - 1], b' ' | b'\t' | b'\r' | b'\n') {
        trim_end -= 1;
    }
    out.push_str(&text[..trim_end]);
    if trim_end > open + 1 && bytes[trim_end - 1] == b',' {
        out.push_str(&format!(" {key} = {value_literal}"));
    } else {
        out.push_str(&format!(", {key} = {value_literal}"));
    }
    out.push_str(&text[trim_end..]);
    Ok((out, None))
}

/// Inserts `thresholds.<key> = <literal>` as a root dotted line right after the
/// last existing root `thresholds.*` dotted assignment (never adding `[thresholds]`).
fn insert_after_root_dotted(
    text: &str,
    key: &str,
    value_literal: &str,
    last: &KeyOccurrence,
) -> (String, Option<String>) {
    let bytes = text.as_bytes();
    let nl = newline_style(text);
    let line_begin = text[..last.value_start].rfind('\n').map_or(0, |i| i + 1);
    let indent_len = text[line_begin..]
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();
    let indent = &text[line_begin..line_begin + indent_len];
    let ins = next_line_start(bytes, last.value_end);
    let entry = format!("{indent}thresholds.{key} = {value_literal}{nl}");
    let mut out = String::with_capacity(text.len() + entry.len() + 2);
    out.push_str(&text[..ins]);
    if ins == text.len() && !text.is_empty() && !text.ends_with('\n') {
        out.push_str(nl);
    }
    out.push_str(&entry);
    out.push_str(&text[ins..]);
    (out, None)
}

/// Rewrites or inserts a numeric threshold in `thresholds` with byte-identical
/// preservation of every other byte (comments, CRLF, whitespace, unrelated tables).
/// Supports `[thresholds]` sections, root inline `thresholds = { ... }` tables, and
/// root dotted `thresholds.<key> = ...` lines; never emits a duplicate `[thresholds]`.
///
/// Returns `(new_text, old_raw_value)` where `old_raw_value` is `None` when the key
/// was absent and inserted. Non-numeric existing values return `Err`.
pub fn set_threshold_number(
    text: &str,
    key: &str,
    value_literal: &str,
) -> Result<(String, Option<String>), String> {
    let res = scan(text);
    let dotted = format!("thresholds.{key}");
    if let Some(occ) = res.keys.iter().find(|k| k.dotted_path == dotted) {
        return replace_numeric_span(text, occ.value_start, occ.value_end, value_literal, key);
    }

    if let Some(inline) = res
        .keys
        .iter()
        .find(|k| k.table.is_empty() && k.key == "thresholds")
    {
        if inline.value_kind != ValueKind::InlineTable {
            return Err(format!(
                "refusing to update `{key}`: root `thresholds` is not a table"
            ));
        }
        if let Some((_, vstart, vend)) = find_entry_in_inline_table(
            text.as_bytes(),
            inline.value_start,
            inline.value_end,
            &[key.to_string()],
        ) {
            return replace_numeric_span(text, vstart, vend, value_literal, key);
        }
        return insert_into_inline_table(text, inline, key, value_literal);
    }

    let nl = newline_style(text);
    if let Some(ins) = section_insert_offset(text, "thresholds") {
        let entry = format!("{key} = {value_literal}{nl}");
        let mut out = String::with_capacity(text.len() + entry.len() + 2);
        out.push_str(&text[..ins]);
        if ins == text.len() && !text.is_empty() && !text.ends_with('\n') {
            out.push_str(nl);
        }
        out.push_str(&entry);
        out.push_str(&text[ins..]);
        return Ok((out, None));
    }

    if let Some(last_dotted) = res
        .keys
        .iter()
        .rfind(|k| k.table.is_empty() && k.dotted_path.starts_with("thresholds."))
    {
        return Ok(insert_after_root_dotted(
            text,
            key,
            value_literal,
            last_dotted,
        ));
    }

    let mut out = String::with_capacity(text.len() + key.len() + value_literal.len() + 32);
    out.push_str(text);
    if !text.is_empty() {
        if !text.ends_with('\n') {
            out.push_str(nl);
        }
        out.push_str(nl);
    }
    out.push_str(&format!("[thresholds]{nl}{key} = {value_literal}{nl}"));
    Ok((out, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splice_preserves_comments_crlf_inline_tables_and_indent() {
        let text = "# header comment\r\nstrict_config = true\r\n\r\n[providers]\r\ncoverage = { enabled = true, command = \"cargo-llvm-cov\" } # inline\r\n\r\n[thresholds]\r\n  # floor comment\r\n  min_line_coverage = 0.80 # floor inline\r\nmax_function_lines = 100\r\nmin_line_coverage_extra = 0.5\r\n";
        let (out, old) = set_threshold_number(text, "min_line_coverage", "0.93").unwrap();
        assert_eq!(old.as_deref(), Some("0.80"));
        let expected = text.replace("min_line_coverage = 0.80", "min_line_coverage = 0.93");
        assert_eq!(out, expected);
        // Everything outside value span byte-identical including CRLF.
        assert_eq!(out.matches("\r\n").count(), text.matches("\r\n").count());
        assert!(out.contains("min_line_coverage = 0.93 # floor inline\r\n"));
        assert!(out.contains("min_line_coverage_extra = 0.5\r\n"));
    }

    #[test]
    fn never_rewrites_comments_strings_or_dotted_traps() {
        let text = "# min_line_coverage = 0.1\nnote = \"min_line_coverage = 0.1\"\n[thresholds]\nmin_line_coverage = 0.75\nother_min_line_coverage = 0.4\n";
        let (out, _) = set_threshold_number(text, "min_line_coverage", "0.80").unwrap();
        assert_eq!(
            out,
            "# min_line_coverage = 0.1\nnote = \"min_line_coverage = 0.1\"\n[thresholds]\nmin_line_coverage = 0.80\nother_min_line_coverage = 0.4\n"
        );
    }

    #[test]
    fn handles_dotted_threshold_key_at_root_and_quoted_keys() {
        // Valid TOML: root dotted keys only (no [thresholds] header alongside them).
        let text =
            "thresholds.min_line_coverage = 0.81 # dotted\nthresholds.max_function_lines = 120\n";
        let (out, old) = set_threshold_number(text, "min_line_coverage", "0.82").unwrap();
        assert_eq!(old.as_deref(), Some("0.81"));
        assert!(out.starts_with("thresholds.min_line_coverage = 0.82 # dotted\n"));
        assert_eq!(
            out,
            "thresholds.min_line_coverage = 0.82 # dotted\nthresholds.max_function_lines = 120\n"
        );
        // Insert missing key next to root dotted keys (no duplicate [thresholds]).
        let (out_dotted, _) = set_threshold_number(
            "thresholds.max_function_lines = 120",
            "min_line_coverage",
            "0.90",
        )
        .unwrap();
        assert_eq!(
            out_dotted,
            "thresholds.max_function_lines = 120\nthresholds.min_line_coverage = 0.90\n"
        );
        assert!(toml::from_str::<crate::config::Config>(&out_dotted).is_ok());

        let quoted = "[thresholds]\n\"max_function_lines\" = 120\n";
        let (out2, old2) = set_threshold_number(quoted, "max_function_lines", "90").unwrap();
        assert_eq!(old2.as_deref(), Some("120"));
        assert_eq!(out2, "[thresholds]\n\"max_function_lines\" = 90\n");
    }

    #[test]
    fn inline_thresholds_table_update_and_insert_stay_valid_toml() {
        let raw = "thresholds = { min_line_coverage = 0.80, max_function_lines = 100 } # c\n";
        let (upd, old) = set_threshold_number(raw, "min_line_coverage", "0.93").unwrap();
        assert_eq!(old.as_deref(), Some("0.80"));
        assert_eq!(
            upd,
            "thresholds = { min_line_coverage = 0.93, max_function_lines = 100 } # c\n"
        );

        let (ins, old2) = set_threshold_number(
            "thresholds = { max_function_lines = 100 } # c\n",
            "min_line_coverage",
            "0.93",
        )
        .unwrap();
        assert_eq!(old2, None);
        assert_eq!(
            ins,
            "thresholds = { max_function_lines = 100, min_line_coverage = 0.93 } # c\n"
        );
        for text in [upd, ins] {
            assert!(toml::from_str::<toml::Value>(&text).is_ok(), "{text}");
            let cfg: crate::config::Config = toml::from_str(&text).unwrap();
            assert_eq!(cfg.thresholds.min_line_coverage, Some(0.93));
        }

        assert!(set_threshold_number(
            "thresholds = { min_line_coverage = \"x\" }",
            "min_line_coverage",
            "0.9"
        )
        .is_err());
    }

    #[test]
    fn missing_key_appends_into_existing_or_new_section() {
        let crlf = "[providers]\r\ncoverage = { enabled = true }\r\n\r\n[thresholds]\r\nmax_function_lines = 100\r\n";
        let (out, old) = set_threshold_number(crlf, "min_line_coverage", "0.93").unwrap();
        assert_eq!(old, None);
        assert_eq!(
            out,
            "[providers]\r\ncoverage = { enabled = true }\r\n\r\n[thresholds]\r\nmax_function_lines = 100\r\nmin_line_coverage = 0.93\r\n"
        );

        let no_section = "strict_config = true";
        let (out2, old2) = set_threshold_number(no_section, "min_line_coverage", "0.90").unwrap();
        assert_eq!(old2, None);
        assert_eq!(
            out2,
            "strict_config = true\n\n[thresholds]\nmin_line_coverage = 0.90\n"
        );
        let parsed = crate::config::Config::from_toml_str(&out2).unwrap();
        assert_eq!(parsed.thresholds.min_line_coverage, Some(0.90));
    }

    #[test]
    fn non_numeric_value_refused_and_multiline_strings_skipped() {
        let text = "bio = \"\"\"\n[thresholds]\nmin_line_coverage = 0.10\n\"\"\"\n[thresholds]\nmin_line_coverage = \"high\"\n";
        assert_eq!(find_key_line(text, "thresholds.min_line_coverage"), Some(6));
        let before = text.as_bytes().to_vec();
        let err = set_threshold_number(text, "min_line_coverage", "0.90").unwrap_err();
        assert!(err.contains("not numeric"), "{err}");
        assert_eq!(before, text.as_bytes());
    }

    #[test]
    fn find_key_line_handles_sections_dotted_and_inline_providers() {
        let text = "strict_config = true\n[providers]\ndead_code = { enabled = false, rustflags = \"-W dead_code\" } # c\n[thresholds]\nmin_line_coverage = 0.7\n";
        assert_eq!(find_key_line(text, "providers.dead_code.enabled"), Some(3));
        assert_eq!(
            find_key_line(text, "providers.dead_code.rustflags"),
            Some(3)
        );
        assert_eq!(find_key_line(text, "thresholds.min_line_coverage"), Some(5));
        assert_eq!(find_section_line(text, "thresholds"), Some(4));

        let sub = "[providers.dead_code]\nrustflags = \"-W dead_code\"\nenabled = false\n";
        assert_eq!(find_key_line(sub, "providers.dead_code.enabled"), Some(3));
    }
}
