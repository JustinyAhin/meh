use crate::Output;
use meh_proto::event::Live;

const MAX_BUFFER_BYTES: usize = 16 * 1024;
const MAX_SUMMARY_CHARS: usize = 360;
const FALLBACK_CHARS: usize = 80;

#[derive(Default)]
pub struct ThoughtLine {
    buffer: String,
    emitted: Option<String>,
    started: bool,
}

impl ThoughtLine {
    pub fn clear(&mut self) {
        self.buffer.clear();
        self.emitted = None;
        self.started = false;
    }

    pub fn start(&mut self) -> Output {
        self.clear();
        self.started = true;
        Output::Live(Live::Thinking { summary: None })
    }

    pub fn push(&mut self, chunk: &str) -> Option<Output> {
        if !chunk.is_empty() {
            self.buffer.push_str(chunk);
            trim_buffer(&mut self.buffer);
        }
        let summary = self.summary();
        if !self.started {
            self.started = true;
            self.emitted = summary.clone();
            return Some(Output::Live(Live::Thinking { summary }));
        }
        if summary.is_some() && summary != self.emitted {
            self.emitted = summary.clone();
            return Some(Output::Live(Live::Thinking { summary }));
        }
        None
    }

    fn summary(&self) -> Option<String> {
        let (heading, body) = latest_section(&self.buffer);
        if let Some(excerpt) =
            extract_paragraph_summary(&body, heading.is_some(), self.emitted.is_none())
        {
            return Some(excerpt);
        }
        heading.and_then(|heading| clean_summary(&plain_text(&heading)))
    }
}

fn trim_buffer(buffer: &mut String) {
    if buffer.len() <= MAX_BUFFER_BYTES * 2 {
        return;
    }
    let mut cut = buffer.len() - MAX_BUFFER_BYTES;
    while cut < buffer.len() && !buffer.is_char_boundary(cut) {
        cut += 1;
    }
    if let Some(offset) = buffer[cut..].find('\n') {
        buffer.drain(..cut + offset + 1);
    } else {
        buffer.drain(..cut);
    }
}

fn latest_section(markdown: &str) -> (Option<String>, String) {
    let mut heading = None;
    let mut body = String::new();
    let mut fence: Option<(char, usize)> = None;
    let normalized = markdown.replace("\r\n", "\n").replace('\r', "\n");
    let parts: Vec<&str> = normalized.split('\n').collect();
    for (idx, line) in parts.iter().enumerate() {
        let is_last = idx + 1 == parts.len();
        let trimmed = line.trim_start();
        if let Some((marker, count)) = fence {
            if is_closing_fence(trimmed, marker, count) {
                fence = None;
            }
            continue;
        }
        if let Some(opened) = opening_fence(trimmed) {
            fence = Some(opened);
            continue;
        }
        if let Some(found) = heading_line(line) {
            heading = Some(found.to_owned());
            body.clear();
            continue;
        }
        body.push_str(line);
        if !is_last {
            body.push('\n');
        }
    }
    (heading, body)
}

fn opening_fence(trimmed: &str) -> Option<(char, usize)> {
    let marker = trimmed.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == marker).count();
    if count < 3 {
        return None;
    }
    if marker == '`' && trimmed[count..].contains('`') {
        return None;
    }
    Some((marker, count))
}

fn is_closing_fence(trimmed: &str, marker: char, min_count: usize) -> bool {
    let count = trimmed.chars().take_while(|&c| c == marker).count();
    count >= min_count && trimmed[count..].trim().is_empty()
}

fn heading_line(line: &str) -> Option<&str> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let trimmed = line[indent..].trim_end();
    let inner = trimmed.strip_prefix("**")?.strip_suffix("**")?;
    let inner = inner.trim();
    (!inner.is_empty() && !inner.contains('*')).then_some(inner)
}

fn extract_paragraph_summary(
    body: &str,
    has_heading: bool,
    allow_fallback: bool,
) -> Option<String> {
    let mut paragraphs: Vec<(String, bool)> = Vec::new();
    let mut current = String::new();
    for line in body.split('\n') {
        if line.trim().is_empty() {
            if !current.trim().is_empty() {
                paragraphs.push((std::mem::take(&mut current), true));
            }
        } else {
            if !current.is_empty() {
                current.push('\n');
            }
            current.push_str(line);
        }
    }
    if !current.trim().is_empty() {
        paragraphs.push((current, false));
    }
    for (idx, (paragraph, closed)) in paragraphs.iter().enumerate().rev() {
        let plain = collapse_whitespace(&plain_text(paragraph));
        if plain.is_empty() {
            continue;
        }
        if let Some(sentences) = complete_sentences(&plain) {
            return Some(sentences);
        }
        if *closed {
            return clean_summary(&plain);
        }
        if idx == 0 && !has_heading && allow_fallback && plain.chars().count() >= FALLBACK_CHARS {
            return fallback_prefix(&plain);
        }
    }
    None
}

fn complete_sentences(text: &str) -> Option<String> {
    let ends = sentence_ends(text);
    if ends.is_empty() {
        return None;
    }
    let mut chosen = ends[0];
    for &end in &ends {
        if text[..end].chars().count() <= MAX_SUMMARY_CHARS {
            chosen = end;
        } else {
            break;
        }
    }
    clean_summary(&text[..chosen])
}

fn fallback_prefix(text: &str) -> Option<String> {
    if text.chars().count() < FALLBACK_CHARS {
        return None;
    }
    let mut cut = text
        .char_indices()
        .nth(FALLBACK_CHARS - 1)
        .map_or(text.len(), |(idx, _)| idx);
    if let Some(space) = text[..cut].rfind(' ')
        && space > cut / 2
    {
        cut = space;
    }
    let prefix = text[..cut].trim_end();
    (!prefix.is_empty()).then(|| format!("{prefix}…"))
}

fn is_abbreviation(before: &str) -> bool {
    let lower = before.to_ascii_lowercase();
    for abbr in ["e.g", "i.e", "vs", "cf"] {
        if let Some(rest) = lower.strip_suffix(abbr)
            && rest.chars().last().is_none_or(|c| !c.is_alphanumeric())
        {
            return true;
        }
    }
    let trimmed = before.trim_start();
    !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit())
}

fn sentence_ends(text: &str) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if matches!(ch, '。' | '！' | '？') {
            let mut end = idx + ch.len_utf8();
            while let Some(&(_, next)) = chars.peek() {
                if matches!(next, '"' | '\'' | '”' | '’' | ')' | '」' | '』') {
                    end += next.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            ends.push(end);
            continue;
        }
        if matches!(ch, '.' | '?' | '!') {
            if ch == '.' && is_abbreviation(&text[..idx]) {
                continue;
            }
            let mut end = idx + ch.len_utf8();
            while let Some(&(_, next)) = chars.peek() {
                if matches!(next, '"' | '\'' | '”' | '’' | ')') {
                    end += next.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            let at_end = chars.peek().is_none();
            let before_space = chars.peek().is_some_and(|&(_, next)| next.is_whitespace());
            if before_space || (at_end && (ch != '.' || text[..idx].contains(' '))) {
                ends.push(end);
            }
        }
    }
    ends
}

fn plain_text(input: &str) -> String {
    let unlinked = strip_links(input);
    let mut out = String::with_capacity(unlinked.len());
    let mut lines = unlinked.lines().peekable();
    while let Some(line) = lines.next() {
        let trimmed = strip_leading_markers(line.trim());
        out.push_str(&strip_emphasis(trimmed));
        if lines.peek().is_some() {
            out.push(' ');
        }
    }
    out
}

fn strip_leading_markers(mut line: &str) -> &str {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if hashes > 0 && line.as_bytes().get(hashes) == Some(&b' ') {
        line = line[hashes + 1..].trim_start();
    }
    if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
        line = rest.trim_start();
    }
    line
}

fn strip_links(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('[') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(mid) = after.find("](") else {
            out.push('[');
            rest = after;
            continue;
        };
        let label = &after[..mid];
        let url_part = &after[mid + 2..];
        let Some(end) = url_part.find(')') else {
            out.push('[');
            rest = after;
            continue;
        };
        if label.contains('\n') || url_part[..end].contains('\n') {
            out.push('[');
            rest = after;
            continue;
        }
        out.push_str(label);
        rest = &url_part[end + 1..];
    }
    out.push_str(rest);
    out
}

fn strip_emphasis(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`') {
                out.push_str(&after[..end]);
                rest = &after[end + 1..];
                continue;
            }
            out.push('`');
            rest = after;
            continue;
        }
        if let Some(after) = rest.strip_prefix("**") {
            let can_open = after.chars().next().is_some_and(|c| !c.is_whitespace());
            if can_open && let Some(end) = after.find("**") {
                let inner = &after[..end];
                if !inner.is_empty()
                    && inner.chars().last().is_some_and(|c| !c.is_whitespace())
                    && !inner.contains('`')
                {
                    out.push_str(inner);
                    rest = &after[end + 2..];
                    continue;
                }
            }
            out.push_str("**");
            rest = after;
            continue;
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

fn collapse_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_summary(input: &str) -> Option<String> {
    let collapsed = collapse_whitespace(input);
    if collapsed.is_empty() {
        return None;
    }
    if collapsed.chars().count() <= MAX_SUMMARY_CHARS {
        return Some(collapsed);
    }
    let mut cut = collapsed
        .char_indices()
        .nth(MAX_SUMMARY_CHARS - 1)
        .map_or(collapsed.len(), |(idx, _)| idx);
    if let Some(space) = collapsed[..cut].rfind(' ')
        && space > cut / 2
    {
        cut = space;
    }
    Some(format!("{}…", collapsed[..cut].trim_end()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary_of(output: Option<Output>) -> Option<Option<String>> {
        match output {
            Some(Output::Live(Live::Thinking { summary })) => Some(summary),
            None => None,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn heading_emits_immediately_then_advances_to_body_and_next_heading() {
        let mut thought = ThoughtLine::default();
        assert_eq!(summary_of(thought.push("**Checking")), Some(None));
        assert_eq!(
            summary_of(thought.push(" delivery**")),
            Some(Some("Checking delivery".into()))
        );
        assert_eq!(summary_of(thought.push("\nLooking at ")), None);
        assert_eq!(
            summary_of(thought.push("session.rs.\n\n")),
            Some(Some("Looking at session.rs.".into()))
        );
        assert_eq!(summary_of(thought.push("**Updating")), None);
        assert_eq!(
            summary_of(thought.push(" read point**\n")),
            Some(Some("Updating read point".into()))
        );
        assert_eq!(
            summary_of(thought.push("More detail here.")),
            Some(Some("More detail here.".into()))
        );
    }

    #[test]
    fn heading_inside_code_fence_is_ignored() {
        let mut thought = ThoughtLine::default();
        assert_eq!(
            summary_of(thought.push("**Real heading**\n```\n**Not a heading**\n```\n")),
            Some(Some("Real heading".into()))
        );
    }

    #[test]
    fn single_and_multi_sentence_prose_streams_cleanly_without_trailing_space() {
        let mut thought = ThoughtLine::default();
        assert_eq!(
            summary_of(thought.push("Initial layout reveals ")),
            Some(None)
        );
        assert_eq!(
            summary_of(thought.push("generic clutter.")),
            Some(Some("Initial layout reveals generic clutter.".into()))
        );
        assert_eq!(
            summary_of(thought.push(" Rebuilding from real span aggregates.")),
            Some(Some(
                "Initial layout reveals generic clutter. Rebuilding from real span aggregates."
                    .into()
            ))
        );
        assert_eq!(summary_of(thought.push("\n\nNext ")), None);
        assert_eq!(
            summary_of(thought.push("paragraph finishes here.")),
            Some(Some("Next paragraph finishes here.".into()))
        );
    }

    #[test]
    fn long_unpunctuated_thought_emits_stable_fallback_once() {
        let mut thought = ThoughtLine::default();
        let first = "inspecting the live status replay path across the worker and gateway without any sentence punctuation yet";
        let emitted = summary_of(thought.push(first)).flatten().unwrap();
        assert!(emitted.ends_with('…'), "{emitted}");
        assert_eq!(
            summary_of(thought.push(" and more words keep coming")),
            None
        );
        assert!(
            summary_of(thought.push(" until it ends."))
                .flatten()
                .is_some_and(|s| s.ends_with("until it ends."))
        );
    }

    #[test]
    fn keeps_literal_double_asterisks_in_globs_and_strips_links_and_backticks() {
        let mut thought = ThoughtLine::default();
        assert_eq!(
            summary_of(
                thought.push("Compare **/*.ts and [notes](file:///a) in `session.rs`. More")
            ),
            Some(Some("Compare **/*.ts and notes in session.rs.".into()))
        );
        assert_eq!(
            summary_of(thought.push("\n**Updating [the tests](file:///a.rs) in `session.rs`**\n")),
            Some(Some("Updating the tests in session.rs".into()))
        );
    }

    #[test]
    fn sentences_ending_in_digits_emit_while_leading_list_numbers_do_not() {
        let mut thought = ThoughtLine::default();
        assert_eq!(
            summary_of(thought.push("Checked issue 123.")),
            Some(Some("Checked issue 123.".into()))
        );
        assert_eq!(
            summary_of(thought.push(" Returns 404.")),
            Some(Some("Checked issue 123. Returns 404.".into()))
        );
        thought.clear();
        assert_eq!(summary_of(thought.push("1. First")), Some(None));
        assert_eq!(
            summary_of(thought.push(" step.")),
            Some(Some("1. First step.".into()))
        );
    }

    #[test]
    fn clear_resets_for_the_next_block() {
        let mut thought = ThoughtLine::default();
        thought.push("**First**\n");
        thought.clear();
        assert_eq!(
            summary_of(thought.push("**First**\n")),
            Some(Some("First".into()))
        );
    }
}
