use similar::{Algorithm, DiffOp, capture_diff_slices};
use std::ops::Range;

const MAX_INTRALINE_BYTES: usize = 2000;
const MAX_INTRALINE_BLOCK: usize = 64;
const MAX_PREALLOC_LINES: usize = 65_536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old_number: Option<u32>,
    pub new_number: Option<u32>,
    pub text: String,
    pub changed: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
    pub context: String,
    pub lines: Vec<DiffLine>,
}

impl Hunk {
    pub fn range_label(&self) -> String {
        if self.new_count == 0 {
            return match self.old_count {
                0 | 1 => format!("Line {} removed", self.old_start),
                count => format!(
                    "Lines {}–{} removed",
                    self.old_start,
                    self.old_start.saturating_add(count - 1)
                ),
            };
        }
        match self.new_count {
            1 => format!("Line {}", self.new_start),
            count => format!(
                "Lines {}–{}",
                self.new_start,
                self.new_start.saturating_add(count - 1)
            ),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedDiff {
    pub hunks: Vec<Hunk>,
    pub added: u32,
    pub removed: u32,
    pub is_binary: bool,
    max_line_number: u32,
    max_line_chars: usize,
    total_lines: usize,
}

impl ParsedDiff {
    pub fn is_empty(&self) -> bool {
        self.total_lines == 0
    }

    pub fn max_line_number(&self) -> u32 {
        self.max_line_number
    }

    pub fn max_line_chars(&self) -> usize {
        self.max_line_chars
    }

    pub fn total_lines(&self) -> usize {
        self.total_lines
    }
}

pub fn parse(text: &str) -> ParsedDiff {
    let mut parsed = parse_lines(text);
    for hunk in &mut parsed.hunks {
        annotate_intraline(&mut hunk.lines);
    }
    parsed
}

pub fn parse_lines(text: &str) -> ParsedDiff {
    let mut parsed = ParsedDiff::default();
    let mut current: Option<Hunk> = None;
    let mut old_line = 0_u32;
    let mut new_line = 0_u32;

    for raw in text.lines() {
        if current.is_none() && (raw.starts_with("Binary files ") || raw == "GIT binary patch") {
            parsed.is_binary = true;
            continue;
        }
        if let Some(hunk) = parse_hunk_header(raw) {
            if let Some(finished) = current.replace(hunk) {
                parsed.hunks.push(finished);
            }
            if let Some(hunk) = &current {
                old_line = hunk.old_start;
                new_line = hunk.new_start;
            }
            continue;
        }
        let Some(hunk) = current.as_mut() else {
            continue;
        };
        if raw.starts_with('\\') {
            continue;
        }
        match raw.as_bytes().first().copied() {
            Some(b'+') => {
                let text = expand_tabs(&raw[1..]);
                parsed.max_line_chars = parsed.max_line_chars.max(display_columns(&text));
                parsed.max_line_number = parsed.max_line_number.max(new_line);
                parsed.total_lines += 1;
                hunk.lines.push(DiffLine {
                    kind: LineKind::Added,
                    old_number: None,
                    new_number: Some(new_line),
                    text,
                    changed: Vec::new(),
                });
                new_line = new_line.saturating_add(1);
                parsed.added = parsed.added.saturating_add(1);
            }
            Some(b'-') => {
                let text = expand_tabs(&raw[1..]);
                parsed.max_line_chars = parsed.max_line_chars.max(display_columns(&text));
                parsed.max_line_number = parsed.max_line_number.max(old_line);
                parsed.total_lines += 1;
                hunk.lines.push(DiffLine {
                    kind: LineKind::Removed,
                    old_number: Some(old_line),
                    new_number: None,
                    text,
                    changed: Vec::new(),
                });
                old_line = old_line.saturating_add(1);
                parsed.removed = parsed.removed.saturating_add(1);
            }
            Some(b' ') => {
                let text = expand_tabs(&raw[1..]);
                parsed.max_line_chars = parsed.max_line_chars.max(display_columns(&text));
                parsed.max_line_number = parsed.max_line_number.max(old_line).max(new_line);
                parsed.total_lines += 1;
                hunk.lines.push(DiffLine {
                    kind: LineKind::Context,
                    old_number: Some(old_line),
                    new_number: Some(new_line),
                    text,
                    changed: Vec::new(),
                });
                old_line = old_line.saturating_add(1);
                new_line = new_line.saturating_add(1);
            }
            None => {
                parsed.max_line_number = parsed.max_line_number.max(old_line).max(new_line);
                parsed.total_lines += 1;
                hunk.lines.push(DiffLine {
                    kind: LineKind::Context,
                    old_number: Some(old_line),
                    new_number: Some(new_line),
                    text: String::new(),
                    changed: Vec::new(),
                });
                old_line = old_line.saturating_add(1);
                new_line = new_line.saturating_add(1);
            }
            _ => {}
        }
    }

    if let Some(finished) = current {
        parsed.hunks.push(finished);
    }

    parsed
}

fn display_columns(text: &str) -> usize {
    if text.is_ascii() {
        return text.len();
    }
    text.chars()
        .map(|ch| if is_wide_char(ch) { 2 } else { 1 })
        .sum()
}

fn is_wide_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    )
}

fn expand_tabs(text: &str) -> String {
    if text.contains('\t') {
        text.replace('\t', "    ")
    } else {
        text.to_owned()
    }
}

fn parse_hunk_header(line: &str) -> Option<Hunk> {
    let rest = line.strip_prefix("@@ -")?;
    let end = rest.find(" @@")?;
    let ranges = &rest[..end];
    let context = rest[end + 3..].trim().to_owned();
    let (old_part, new_part) = ranges.split_once(" +")?;
    let (old_start, old_count) = parse_range(old_part)?;
    let (new_start, new_count) = parse_range(new_part)?;
    let capacity = (old_count.saturating_add(new_count) as usize).min(MAX_PREALLOC_LINES);
    Some(Hunk {
        old_start,
        old_count,
        new_start,
        new_count,
        context,
        lines: Vec::with_capacity(capacity),
    })
}

fn parse_range(part: &str) -> Option<(u32, u32)> {
    match part.split_once(',') {
        Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
        None => Some((part.parse().ok()?, 1)),
    }
}

pub fn annotate_intraline(lines: &mut [DiffLine]) {
    annotate_intraline_range(lines, 0..lines.len());
}

pub fn annotate_intraline_range(lines: &mut [DiffLine], range: Range<usize>) {
    let _ = annotate_intraline_range_visited(lines, range);
}

fn annotate_intraline_range_visited(lines: &mut [DiffLine], range: Range<usize>) -> usize {
    let mut start = range.start.min(lines.len());
    let mut end = range.end.min(lines.len());
    if start >= end {
        return 0;
    }

    let limit = MAX_INTRALINE_BLOCK + 1;
    if lines[start].kind == LineKind::Added {
        let mut walked = 0;
        while start > 0 && walked < limit && lines[start - 1].kind == LineKind::Added {
            start -= 1;
            walked += 1;
        }
        if walked < limit {
            let mut rem_walked = 0;
            while start > 0 && rem_walked < limit && lines[start - 1].kind == LineKind::Removed {
                start -= 1;
                rem_walked += 1;
            }
        }
    } else if lines[start].kind == LineKind::Removed {
        let mut walked = 0;
        while start > 0 && walked < limit && lines[start - 1].kind == LineKind::Removed {
            start -= 1;
            walked += 1;
        }
    }

    if lines[end - 1].kind == LineKind::Removed {
        let mut walked = 0;
        while end < lines.len() && walked < limit && lines[end].kind == LineKind::Removed {
            end += 1;
            walked += 1;
        }
        if walked < limit {
            let mut add_walked = 0;
            while end < lines.len() && add_walked < limit && lines[end].kind == LineKind::Added {
                end += 1;
                add_walked += 1;
            }
        }
    } else if lines[end - 1].kind == LineKind::Added {
        let mut walked = 0;
        while end < lines.len() && walked < limit && lines[end].kind == LineKind::Added {
            end += 1;
            walked += 1;
        }
    }

    let visited = end - start;
    let mut at = start;
    while at < end {
        if lines[at].kind != LineKind::Removed {
            at += 1;
            continue;
        }
        let rem_start = at;
        while at < end && lines[at].kind == LineKind::Removed {
            at += 1;
        }
        let rem_end = at;
        let add_start = at;
        while at < end && lines[at].kind == LineKind::Added {
            at += 1;
        }
        let add_end = at;
        let rem_len = rem_end - rem_start;
        let add_len = add_end - add_start;
        if add_len == 0 || rem_len > MAX_INTRALINE_BLOCK || add_len > MAX_INTRALINE_BLOCK {
            continue;
        }
        for pair in 0..rem_len.min(add_len) {
            let (removed_spans, added_spans) =
                intraline_spans(&lines[rem_start + pair].text, &lines[add_start + pair].text);
            lines[rem_start + pair].changed = removed_spans;
            lines[add_start + pair].changed = added_spans;
        }
    }
    visited
}

fn intraline_spans(old: &str, new: &str) -> (Vec<Span>, Vec<Span>) {
    if old.is_empty()
        || new.is_empty()
        || old.len() > MAX_INTRALINE_BYTES
        || new.len() > MAX_INTRALINE_BYTES
        || old == new
    {
        return (Vec::new(), Vec::new());
    }
    let old_tokens = tokenize(old);
    let new_tokens = tokenize(new);

    let mut prefix = 0_usize;
    let mut equal_bytes = 0_usize;
    let min_len = old_tokens.len().min(new_tokens.len());
    while prefix < min_len && old_tokens[prefix].text == new_tokens[prefix].text {
        equal_bytes += old_tokens[prefix].text.len();
        prefix += 1;
    }

    let mut suffix = 0_usize;
    while suffix < min_len - prefix
        && old_tokens[old_tokens.len() - 1 - suffix].text
            == new_tokens[new_tokens.len() - 1 - suffix].text
    {
        equal_bytes += old_tokens[old_tokens.len() - 1 - suffix].text.len();
        suffix += 1;
    }

    let old_mid = &old_tokens[prefix..old_tokens.len() - suffix];
    let new_mid = &new_tokens[prefix..new_tokens.len() - suffix];

    let mut old_spans = Vec::new();
    let mut new_spans = Vec::new();

    if old_mid.is_empty() {
        push_span(&mut new_spans, new_mid);
    } else if new_mid.is_empty() {
        push_span(&mut old_spans, old_mid);
    } else {
        let old_slices: Vec<&str> = old_mid.iter().map(|token| token.text).collect();
        let new_slices: Vec<&str> = new_mid.iter().map(|token| token.text).collect();
        let ops = capture_diff_slices(Algorithm::Patience, &old_slices, &new_slices);

        for op in ops {
            match op {
                DiffOp::Equal { old_index, len, .. } => {
                    for token in &old_mid[old_index..old_index + len] {
                        equal_bytes += token.text.len();
                    }
                }
                DiffOp::Delete {
                    old_index, old_len, ..
                } => push_span(&mut old_spans, &old_mid[old_index..old_index + old_len]),
                DiffOp::Insert {
                    new_index, new_len, ..
                } => push_span(&mut new_spans, &new_mid[new_index..new_index + new_len]),
                DiffOp::Replace {
                    old_index,
                    old_len,
                    new_index,
                    new_len,
                } => {
                    push_span(&mut old_spans, &old_mid[old_index..old_index + old_len]);
                    push_span(&mut new_spans, &new_mid[new_index..new_index + new_len]);
                }
            }
        }
    }

    if equal_bytes == 0 || equal_bytes * 20 < (old.len() + new.len()) * 3 {
        return (Vec::new(), Vec::new());
    }

    (old_spans, new_spans)
}

struct Piece<'a> {
    start: usize,
    text: &'a str,
}

fn push_span(spans: &mut Vec<Span>, tokens: &[Piece<'_>]) {
    let (Some(first), Some(last)) = (tokens.first(), tokens.last()) else {
        return;
    };
    let span = Span {
        start: first.start,
        end: last.start + last.text.len(),
    };
    if let Some(previous) = spans.last_mut()
        && previous.end == span.start
    {
        previous.end = span.end;
    } else {
        spans.push(span);
    }
}

fn tokenize(text: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some(&(start, ch)) = chars.peek() {
        if is_word_char(ch) {
            chars.next();
            let mut end = start + ch.len_utf8();
            while let Some(&(at, next)) = chars.peek() {
                if !is_word_char(next) {
                    break;
                }
                chars.next();
                end = at + next.len_utf8();
            }
            out.push(Piece {
                start,
                text: &text[start..end],
            });
        } else if ch.is_whitespace() {
            chars.next();
            let mut end = start + ch.len_utf8();
            while let Some(&(at, next)) = chars.peek() {
                if !next.is_whitespace() {
                    break;
                }
                chars.next();
                end = at + next.len_utf8();
            }
            out.push(Piece {
                start,
                text: &text[start..end],
            });
        } else {
            chars.next();
            let end = start + ch.len_utf8();
            out.push(Piece {
                start,
                text: &text[start..end],
            });
        }
    }
    out
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hunks_line_numbers_and_intraline_changes() {
        let raw = "\
diff --git a/docs/adapters.md b/docs/adapters.md
index 111..222 100644
--- a/docs/adapters.md
+++ b/docs/adapters.md
@@ -384,4 +384,5 @@ Set `saved` to `true`
 context line
-Send `thinks` while reasoning.
+Send `thinks` while reasoning, or `thinking` with a summary
+when the agent provides one.
 tail
";
        let diff = parse(raw);
        assert!(!diff.is_binary);
        assert_eq!((diff.added, diff.removed), (2, 1));
        assert_eq!(diff.hunks.len(), 1);
        let hunk = &diff.hunks[0];
        assert_eq!(hunk.range_label(), "Lines 384–388");
        assert_eq!(hunk.context, "Set `saved` to `true`");
        assert_eq!(hunk.lines.len(), 5);
        assert_eq!(
            (hunk.lines[0].old_number, hunk.lines[0].new_number),
            (Some(384), Some(384))
        );
        assert_eq!(
            (hunk.lines[1].old_number, hunk.lines[1].new_number),
            (Some(385), None)
        );
        assert_eq!(
            (hunk.lines[2].old_number, hunk.lines[2].new_number),
            (None, Some(385))
        );
        assert_eq!(
            (hunk.lines[3].old_number, hunk.lines[3].new_number),
            (None, Some(386))
        );
        assert_eq!(
            (hunk.lines[4].old_number, hunk.lines[4].new_number),
            (Some(386), Some(387))
        );

        let removed = &hunk.lines[1];
        assert_eq!(removed.changed.len(), 1);
        assert_eq!(
            &removed.text[removed.changed[0].start..removed.changed[0].end],
            "."
        );

        let added = &hunk.lines[2];
        assert_eq!(added.changed.len(), 1);
        assert_eq!(
            &added.text[added.changed[0].start..added.changed[0].end],
            ", or `thinking` with a summary"
        );
        assert!(hunk.lines[3].changed.is_empty());
    }

    #[test]
    fn skips_intraline_on_totally_different_lines_and_handles_binary() {
        let diff = parse("@@ -1 +1 @@\n-foo_bar()\n+completely unrelated sentence 12345\n");
        assert!(diff.hunks[0].lines[0].changed.is_empty());
        assert!(diff.hunks[0].lines[1].changed.is_empty());

        let binary = parse("diff --git a/a.png b/a.png\nBinary files a/a.png and b/a.png differ\n");
        assert!(binary.is_binary);
        assert!(binary.is_empty());
    }

    #[test]
    fn expands_tabs_before_intraline_offsets() {
        let diff = parse("@@ -1 +1 @@\n-\tlet a = 1;\n+\tlet b = 1;\n");
        let removed = &diff.hunks[0].lines[0];
        let added = &diff.hunks[0].lines[1];
        assert_eq!(removed.text, "    let a = 1;");
        assert_eq!(
            &removed.text[removed.changed[0].start..removed.changed[0].end],
            "a"
        );
        assert_eq!(
            &added.text[added.changed[0].start..added.changed[0].end],
            "b"
        );
    }

    #[test]
    fn handles_single_line_and_deleted_only_hunks() {
        let single = parse("@@ -5 +5 @@\n-old\n+new\n");
        assert_eq!(single.hunks[0].range_label(), "Line 5");

        let deleted = parse("@@ -10,3 +9,0 @@\n-a\n-b\n-c\n");
        assert_eq!(deleted.hunks[0].range_label(), "Lines 10–12 removed");
    }

    #[test]
    fn annotate_intraline_range_matches_full_parse_across_block_boundaries() {
        let mut raw = String::from("@@ -1,10 +1,10 @@\n");
        raw.push_str(" context_before\n");
        raw.push_str("-let alpha_one = old_value(1);\n");
        raw.push_str("-let beta_two = old_value(2);\n");
        raw.push_str("+let alpha_one = new_value(1);\n");
        raw.push_str("+let beta_two = new_value(2);\n");
        raw.push_str(" context_after\n");

        let full = parse(&raw);

        let mut split_at_added = parse_lines(&raw);
        annotate_intraline_range(&mut split_at_added.hunks[0].lines, 3..6);
        assert_eq!(split_at_added, full);

        let mut split_at_removed = parse_lines(&raw);
        annotate_intraline_range(&mut split_at_removed.hunks[0].lines, 0..3);
        assert_eq!(split_at_removed, full);
    }

    #[test]
    fn parse_lines_tracks_metrics_and_skips_eager_intraline() {
        let mut raw = String::from("@@ -1,5000 +1,5000 @@\n");
        for i in 0..2500 {
            raw.push_str(&format!("-let item_{i} = old_call({i}, \"alpha\");\n"));
            raw.push_str(&format!("+let item_{i} = new_call({i}, \"beta\");\n"));
        }
        let parsed = parse_lines(&raw);
        assert_eq!(parsed.total_lines(), 5000);
        assert_eq!(parsed.added, 2500);
        assert_eq!(parsed.removed, 2500);
        assert_eq!(parsed.max_line_number(), 2500);
        assert!(parsed.max_line_chars() > 30);
        assert!(
            parsed.hunks[0]
                .lines
                .iter()
                .all(|line| line.changed.is_empty())
        );

        let wide = parse_lines("@@ -1 +1 @@\n+日本語😀\n");
        assert_eq!(wide.max_line_chars(), 8);
    }

    #[test]
    fn annotate_intraline_range_bounds_work_on_oversized_runs() {
        let mut added_only = String::from("@@ -0,0 +1,10000 @@\n");
        for i in 0..10_000 {
            added_only.push_str(&format!("+let line_{i} = {i};\n"));
        }
        let mut parsed = parse_lines(&added_only);
        let mut total_visited = 0_usize;
        for chunk in (0..10_000).step_by(256) {
            let visited = annotate_intraline_range_visited(
                &mut parsed.hunks[0].lines,
                chunk..(chunk + 256).min(10_000),
            );
            assert!(visited <= 256 + 2 * (MAX_INTRALINE_BLOCK + 1), "{visited}");
            total_visited += visited;
        }
        assert!(total_visited < 20_000, "{total_visited}");

        let mut oversized = String::from("@@ -1,80 +1,10 @@\n");
        for i in 0..80 {
            oversized.push_str(&format!("-let same_prefix_{i} = old;\n"));
        }
        for i in 0..10 {
            oversized.push_str(&format!("+let same_prefix_{i} = new;\n"));
        }
        let full = parse(&oversized);
        let mut chunked = parse_lines(&oversized);
        annotate_intraline_range(&mut chunked.hunks[0].lines, 85..90);
        assert_eq!(chunked, full);
    }
}
