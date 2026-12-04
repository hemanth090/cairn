//! A small, dependency-free Markdown scanner.
//!
//! It deliberately parses only what this app edits: headings, quotes, lists, task
//! items, fenced code, inline code, emphasis, links and `[[wikilinks]]`. The editor
//! styles the raw source from these ranges; the storage layer uses the same pass to
//! derive titles, previews and the canvas link graph.

use crate::model::WikiLink;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighlightKind {
    Heading(u8),
    HeadingMarker(u8),
    Strong,
    Emphasis,
    Strike,
    InlineCode,
    Code,
    Quote,
    ListMarker,
    Task(bool),
    WikiLink,
    Link,
    Fence,
    Comment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighlightSpan {
    pub start: usize,
    pub end: usize,
    pub kind: HighlightKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillKind {
    Code,
    Quote,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FillSpec {
    pub start: usize,
    pub end: usize,
    pub kind: FillKind,
}

#[derive(Clone, Debug, Default)]
pub struct Analysis {
    pub highlights: Vec<HighlightSpan>,
    pub fills: Vec<FillSpec>,
    pub links: Vec<WikiLink>,
    pub first_h1: Option<(usize, usize)>,
    pub words: usize,
    pub chars: usize,
}

#[derive(Clone, Debug)]
pub struct MarkdownInfo {
    pub title: String,
    pub preview: String,
    pub links: Vec<WikiLink>,
    pub words: usize,
    pub chars: usize,
    pub analysis: Analysis,
}

pub fn inspect(text: &str, fallback_title: &str) -> MarkdownInfo {
    let analysis = analyze(text);
    let title = analysis
        .first_h1
        .and_then(|(a, b)| text.get(a..b))
        .map(|s| strip_inline(s).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_title.to_string());
    let preview = build_preview(text, analysis.first_h1);
    MarkdownInfo {
        title,
        preview,
        links: analysis.links.clone(),
        words: analysis.words,
        chars: analysis.chars,
        analysis,
    }
}

pub fn analyze(text: &str) -> Analysis {
    let mut out = Analysis {
        words: count_words(text),
        chars: text.chars().count(),
        ..Analysis::default()
    };
    let mut fence: Option<(u8, usize, usize)> = None; // char, len, block start
    let mut quote_start: Option<usize> = None;
    let mut line_start = 0usize;

    while line_start <= text.len() {
        let line_end = text[line_start..]
            .find('\n')
            .map_or(text.len(), |i| line_start + i);
        let next_start = (line_end + 1).min(text.len());
        let line = &text[line_start..line_end];
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();

        // Fenced code blocks.
        let fence_marker = fence_marker(trimmed);
        if let Some((ch, len)) = fence_marker {
            match fence {
                None => {
                    flush_quote(&mut out, &mut quote_start, line_start);
                    fence = Some((ch, len, line_start));
                    out.highlights.push(HighlightSpan {
                        start: line_start,
                        end: line_end,
                        kind: HighlightKind::Fence,
                    });
                }
                Some((open_ch, open_len, block_start))
                    if ch == open_ch
                        && len >= open_len
                        && trimmed.trim_start_matches(ch as char).trim().is_empty() =>
                {
                    out.highlights.push(HighlightSpan {
                        start: line_start,
                        end: line_end,
                        kind: HighlightKind::Fence,
                    });
                    out.fills.push(FillSpec {
                        start: block_start,
                        end: line_end,
                        kind: FillKind::Code,
                    });
                    fence = None;
                }
                Some(_) => {
                    // A fence marker of another length inside a fence is code.
                    out.highlights.push(HighlightSpan {
                        start: line_start,
                        end: line_end,
                        kind: HighlightKind::Code,
                    });
                }
            }
            if fence.is_some()
                && fence
                    .map(|(_, _, start)| start != line_start)
                    .unwrap_or(false)
            {
                // Body line of an open fence.
                if fence_marker.is_none() {
                    out.highlights.push(HighlightSpan {
                        start: line_start,
                        end: line_end,
                        kind: HighlightKind::Code,
                    });
                }
            } else if fence.is_some() {
                // Opening line already recorded above.
            }
            line_start = next_start;
            if line_end == text.len() {
                break;
            }
            continue;
        }

        if let Some((ch, len, block_start)) = fence {
            let _ = (ch, len);
            if trimmed.is_empty() {
                out.fills.push(FillSpec {
                    start: block_start,
                    end: line_end,
                    kind: FillKind::Code,
                });
                fence = None;
            } else {
                out.highlights.push(HighlightSpan {
                    start: line_start,
                    end: line_end,
                    kind: HighlightKind::Code,
                });
                let _ = block_start;
                line_start = next_start;
                if line_end == text.len() {
                    break;
                }
                continue;
            }
        }

        if trimmed.is_empty() {
            flush_quote(&mut out, &mut quote_start, line_start);
            line_start = next_start;
            if line_end == text.len() {
                break;
            }
            continue;
        }

        // Headings.
        if indent <= 3
            && let Some(level) = heading_level(trimmed)
        {
            flush_quote(&mut out, &mut quote_start, line_start);
            let end = line.trim_end().len() + line_start;
            let marker = indent + level as usize + 1;
            let content_start = (line_start + marker).min(line_end);
            if content_start > line_start {
                out.highlights.push(HighlightSpan {
                    start: line_start,
                    end: content_start,
                    kind: HighlightKind::HeadingMarker(level),
                });
            }
            out.highlights.push(HighlightSpan {
                start: content_start,
                end,
                kind: HighlightKind::Heading(level),
            });
            if level == 1 && out.first_h1.is_none() {
                let content_end = line.trim_end_matches('#').trim_end().len() + line_start;
                let content_end = content_end.min(line_end).max(content_start);
                out.first_h1 = Some((content_start, content_end));
            }
            // Links and inline code still matter inside headings.
            scan_inline(text, line_start, line_end, marker, &mut out);
            line_start = next_start;
            if line_end == text.len() {
                break;
            }
            continue;
        }

        // Block quotes.
        if indent <= 3 && trimmed.starts_with('>') {
            if quote_start.is_none() {
                quote_start = Some(line_start);
            }
            let marker = indent;
            out.highlights.push(HighlightSpan {
                start: line_start,
                end: line_end,
                kind: HighlightKind::Quote,
            });
            scan_inline(text, line_start, line_end, marker + 1, &mut out);
            line_start = next_start;
            if line_end == text.len() {
                break;
            }
            continue;
        } else {
            flush_quote(&mut out, &mut quote_start, line_start);
        }

        // Lists, tasks and rules.
        let (content_at, marker_end) = list_marker(line);
        if let Some(marker_end) = marker_end {
            out.highlights.push(HighlightSpan {
                start: line_start + content_at,
                end: line_start + marker_end,
                kind: HighlightKind::ListMarker,
            });
            if let Some((start, end, checked)) = task_marker(line) {
                out.highlights.push(HighlightSpan {
                    start: line_start + start,
                    end: line_start + end,
                    kind: HighlightKind::Task(checked),
                });
            }
            scan_inline(text, line_start, line_end, marker_end, &mut out);
        } else if is_rule(trimmed) {
            out.highlights.push(HighlightSpan {
                start: line_start,
                end: line_end,
                kind: HighlightKind::ListMarker,
            });
        } else {
            scan_inline(text, line_start, line_end, 0, &mut out);
        }

        line_start = next_start;
        if line_end == text.len() {
            break;
        }
    }

    if let Some((_, _, block_start)) = fence {
        out.fills.push(FillSpec {
            start: block_start,
            end: text.len(),
            kind: FillKind::Code,
        });
    }
    flush_quote(&mut out, &mut quote_start, text.len());

    out.highlights
        .retain(|s| s.start < s.end && s.end <= text.len());
    out.fills.retain(|f| f.start < f.end && f.end <= text.len());
    out.links.sort_by_key(|l| l.start);
    out
}

fn flush_quote(out: &mut Analysis, quote_start: &mut Option<usize>, end: usize) {
    if let Some(start) = quote_start.take()
        && start < end
    {
        out.fills.push(FillSpec {
            start,
            end,
            kind: FillKind::Quote,
        });
    }
}

fn fence_marker(trimmed: &str) -> Option<(u8, usize)> {
    for ch in *b"`~" {
        let count = trimmed.as_bytes().iter().take_while(|&&b| b == ch).count();
        if count >= 3 {
            return Some((ch, count));
        }
    }
    None
}

fn heading_level(trimmed: &str) -> Option<u8> {
    let hashes = trimmed
        .as_bytes()
        .iter()
        .take_while(|&&b| b == b'#')
        .count();
    if (1..=6).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ') {
        Some(hashes as u8)
    } else {
        None
    }
}

fn is_rule(trimmed: &str) -> bool {
    let t: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if t.len() < 3 {
        return false;
    }
    t.chars().all(|c| c == '-') || t.chars().all(|c| c == '*') || t.chars().all(|c| c == '_')
}

/// `(indent, marker_end)` in line-local bytes for a list item.
fn list_marker(line: &str) -> (usize, Option<usize>) {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    if indent > 8 {
        return (0, None);
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && matches!(bytes[0], b'-' | b'*' | b'+') && bytes[1] == b' ' {
        return (0, Some(indent + 2));
    }
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 && bytes.get(digits) == Some(&b'.') && bytes.get(digits + 1) == Some(&b' ') {
        return (0, Some(indent + digits + 2));
    }
    (0, None)
}

/// `(start, end, checked)` in line-local bytes for `- [ ]` / `- [x]`.
pub fn task_marker(line: &str) -> Option<(usize, usize, bool)> {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    let bytes = trimmed.as_bytes();
    if bytes.len() < 2 || !matches!(bytes[0], b'-' | b'*' | b'+') || bytes[1] != b' ' {
        return None;
    }
    let marker_start = indent + 2;
    let marker = line.get(marker_start..)?;
    if marker.len() < 3 {
        return None;
    }
    let bytes = marker.as_bytes();
    if bytes[0] == b'[' && bytes[2] == b']' {
        match bytes[1] {
            b' ' => Some((marker_start, marker_start + 3, false)),
            b'x' | b'X' => Some((marker_start, marker_start + 3, true)),
            _ => None,
        }
    } else {
        None
    }
}

fn scan_inline(text: &str, line_start: usize, line_end: usize, offset: usize, out: &mut Analysis) {
    let line = &text[line_start..line_end];
    if offset >= line.len() {
        return;
    }
    let base = line_start + offset;
    let body = &line[offset..];
    let mut i = 0usize;
    let mut claimed: Vec<(usize, usize)> = Vec::new();

    while i < body.len() {
        let rest = &body[i..];
        let next = rest.chars().next().map(char::len_utf8).unwrap_or(1);

        if rest.starts_with('\\') {
            i += next + rest[next..].chars().next().map(char::len_utf8).unwrap_or(0);
            continue;
        }

        // HTML comments.
        if let Some(end) = rest
            .strip_prefix("<!--")
            .and_then(|r| r.find("-->").map(|j| i + 4 + j + 3))
        {
            push_span(
                out,
                &mut claimed,
                base + i,
                base + end,
                HighlightKind::Comment,
            );
            i = end;
            continue;
        }

        // Inline code.
        if rest.starts_with('`') {
            let ticks = rest.bytes().take_while(|&b| b == b'`').count();
            let pat = "`".repeat(ticks);
            if let Some(found) = body[i + ticks..].find(&pat) {
                let end = i + ticks + found + ticks;
                push_span(
                    out,
                    &mut claimed,
                    base + i,
                    base + end,
                    HighlightKind::InlineCode,
                );
                i = end;
                continue;
            }
        }

        // Wikilinks.
        if rest.starts_with("[[")
            && !body[..i].ends_with('!')
            && let Some(found) = rest[2..].find("]]")
        {
            let end = i + 2 + found + 2;
            let inner = &body[i + 2..i + 2 + found];
            let (target, label) = split_wikilink(inner);
            if !target.is_empty() {
                out.links.push(WikiLink {
                    target,
                    label,
                    start: base + i,
                    end: base + end,
                });
                push_span(
                    out,
                    &mut claimed,
                    base + i,
                    base + end,
                    HighlightKind::WikiLink,
                );
            }
            i = end;
            continue;
        }

        // Markdown links.
        if rest.starts_with('[')
            && !rest.starts_with("[[")
            && let Some(close) = find_unescaped(rest, "]", 1)
            && rest[close + 1..].starts_with('(')
            && let Some(end_paren) = find_unescaped(rest, ")", close + 2)
        {
            push_span(
                out,
                &mut claimed,
                base + i,
                base + close + 1,
                HighlightKind::Link,
            );
            i = end_paren + 1;
            continue;
        }

        // Strikethrough, bold, italic.
        if rest.starts_with("~~")
            && let Some(found) = rest[2..].find("~~")
        {
            let end = i + 2 + found + 2;
            push_span(
                out,
                &mut claimed,
                base + i,
                base + end,
                HighlightKind::Strike,
            );
            i = end;
            continue;
        }
        if rest.starts_with("**") || rest.starts_with("__") {
            let pat = &rest[..2];
            if let Some(found) = rest[2..].find(pat) {
                let end = i + 2 + found + 2;
                push_span(
                    out,
                    &mut claimed,
                    base + i,
                    base + end,
                    HighlightKind::Strong,
                );
                i = end;
                continue;
            }
        }
        if rest.starts_with('*') || rest.starts_with('_') {
            let pat = &rest[..1];
            if let Some(found) = rest[1..].find(pat) {
                let end = i + 1 + found + 1;
                if end > i + 2 {
                    push_span(
                        out,
                        &mut claimed,
                        base + i,
                        base + end,
                        HighlightKind::Emphasis,
                    );
                    i = end;
                    continue;
                }
            }
        }

        i += next;
    }
}

fn split_wikilink(inner: &str) -> (String, Option<String>) {
    match inner.split_once('|') {
        Some((target, label)) => (
            target.trim().trim_end_matches(".md").to_string(),
            Some(label.trim().to_string()),
        ),
        None => (inner.trim().trim_end_matches(".md").to_string(), None),
    }
}

fn push_span(
    out: &mut Analysis,
    claimed: &mut Vec<(usize, usize)>,
    start: usize,
    end: usize,
    kind: HighlightKind,
) {
    if start >= end {
        return;
    }
    if claimed.iter().any(|&(a, b)| start < b && end > a) {
        return;
    }
    claimed.push((start, end));
    out.highlights.push(HighlightSpan { start, end, kind });
}

fn find_unescaped(text: &str, pat: &str, from: usize) -> Option<usize> {
    let mut at = from;
    while at < text.len() {
        let found = text[at..].find(pat)? + at;
        let escaped = found > 0 && text.as_bytes().get(found - 1) == Some(&b'\\');
        if !escaped {
            return Some(found);
        }
        at = found + pat.len();
    }
    None
}

pub fn body_without_title(body: &str) -> String {
    let analysis = analyze(body);
    let Some((start, end)) = analysis.first_h1 else {
        return body.to_string();
    };
    let line_start = body[..start].rfind('\n').map_or(0, |i| i + 1);
    let mut line_end = body[end..].find('\n').map_or(body.len(), |i| end + i);
    if body[line_end..].starts_with('\n') {
        line_end += 1;
    }
    if body[line_start..line_end].trim().is_empty() {
        return body.to_string();
    }
    let mut out = String::with_capacity(body.len());
    out.push_str(&body[..line_start]);
    out.push_str(&body[line_end..]);
    out.trim_start_matches('\n').to_string()
}

pub fn build_preview(body: &str, title_range: Option<(usize, usize)>) -> String {
    let mut in_fence = false;
    let mut preview = String::new();
    for (line_start, line) in line_ranges(body) {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || trimmed.is_empty() || is_rule(trimmed) || heading_level(trimmed).is_some() {
            continue;
        }
        if let Some((start, end)) = title_range
            && line_start <= start
            && line_start + line.len() >= end
        {
            continue;
        }
        let cleaned = if trimmed.starts_with('|') {
            table_preview(trimmed)
        } else {
            strip_inline(strip_block_marker(trimmed))
        };
        if cleaned.is_empty() {
            continue;
        }
        if !preview.is_empty() {
            preview.push(' ');
        }
        preview.push_str(&cleaned);
        if preview.len() >= 140 {
            break;
        }
    }
    truncate_chars(&preview, 140)
}

fn table_preview(line: &str) -> String {
    let cells: Vec<&str> = line
        .trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .filter(|cell| !cell.is_empty() && !cell.chars().all(|c| c == '-' || c == ':' || c == ' '))
        .collect();
    cells.join(" · ")
}

fn strip_block_marker(line: &str) -> &str {
    let mut s = line;
    while let Some(rest) = s.strip_prefix('>') {
        s = rest.trim_start();
    }
    if let (_, Some(end)) = list_marker(s) {
        s = &s[end..];
    }
    if let Some((_, end, _)) = task_marker(s) {
        let _ = end;
    }
    s
}

pub fn strip_inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    let bytes = text.as_bytes();
    while i < text.len() {
        if text[i..].starts_with("[[")
            && let Some(found) = text[i + 2..].find("]]")
        {
            let inner = &text[i + 2..i + 2 + found];
            let (target, label) = split_wikilink(inner);
            out.push_str(label.as_deref().unwrap_or(&target));
            i += 2 + found + 2;
            continue;
        }
        if text[i..].starts_with('[')
            && let Some(close) = find_unescaped(text, "]", i + 1)
            && text[close + 1..].starts_with('(')
            && let Some(end) = find_unescaped(text, ")", close + 2)
        {
            out.push_str(&text[i + 1..close]);
            i = end + 1;
            continue;
        }
        if text[i..].starts_with("`") {
            let ticks = text[i..].bytes().take_while(|&b| b == b'`').count();
            let pat = "`".repeat(ticks);
            if let Some(found) = text[i + ticks..].find(&pat) {
                let end = i + ticks + found + ticks;
                out.push_str(&text[i + ticks..i + ticks + found]);
                i = end;
                continue;
            }
        }
        if text[i..].starts_with("**") || text[i..].starts_with("__") || text[i..].starts_with("~~")
        {
            i += 2;
            continue;
        }
        if matches!(bytes[i], b'*' | b'_' | b'`' | b'#') {
            i += 1;
            continue;
        }
        let Some(ch) = text[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    collapse_whitespace(&out)
}

fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            space = true;
        } else {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(ch);
        }
    }
    out.trim().to_string()
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

pub fn count_words(text: &str) -> usize {
    text.split_whitespace()
        .filter(|word| word.chars().any(|c| c.is_alphanumeric()))
        .count()
}

pub fn line_ranges(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut start = 0usize;
    std::iter::from_fn(move || {
        if start > text.len() {
            return None;
        }
        let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
        let line = &text[start..end];
        let next = (end + 1).min(text.len() + 1);
        let item = (start, line);
        if end == text.len() {
            start = text.len() + 1;
        } else {
            start = next;
        }
        Some(item)
    })
}

/// Returns the opening `[[` offset and query when the caret sits inside an unfinished link.
pub fn wikilink_query(text: &str, caret: usize) -> Option<(usize, String)> {
    let before = text.get(..caret)?;
    let open = before.rfind("[[")?;
    let tail = &before[open..];
    if tail.contains("]]") || tail.contains('\n') {
        return None;
    }
    let query = &tail[2..];
    if query.contains('[') || query.contains(']') {
        return None;
    }
    Some((open, query.trim_start().to_string()))
}

pub fn toggle_task(body: &str, marker_start: usize) -> Option<String> {
    let bytes = body.as_bytes();
    if marker_start + 3 > bytes.len() {
        return None;
    }
    if bytes[marker_start] != b'[' || bytes[marker_start + 2] != b']' {
        return None;
    }
    let replacement = if bytes[marker_start + 1] == b' ' {
        "[x]"
    } else {
        "[ ]"
    };
    let mut out = String::with_capacity(body.len());
    out.push_str(&body[..marker_start]);
    out.push_str(replacement);
    out.push_str(&body[marker_start + 3..]);
    Some(out)
}

/// Markdown safe to hand to the rich renderer: wikilinks become real links.
pub fn display_markdown(body: &str) -> String {
    let analysis = analyze(body);
    if analysis.links.is_empty() {
        return body.to_string();
    }
    let mut out = String::with_capacity(body.len());
    let mut last = 0usize;
    for link in analysis.links {
        out.push_str(&body[last..link.start]);
        let label = link.label.as_deref().unwrap_or(&link.target);
        let label = label.replace(']', "\\]");
        let target = link.target.replace(' ', "%20");
        out.push('[');
        out.push_str(&label);
        out.push_str("](rune-note:");
        out.push_str(&target);
        out.push(')');
        last = link.end;
    }
    out.push_str(&body[last..]);
    out
}

/// Toggle the `n`th task marker in the document to `checked`, preserving the rest of the text.
pub fn toggle_task_nth(body: &str, n: usize, checked: bool) -> Option<String> {
    let mut seen = 0usize;
    let mut line_start = 0usize;
    for line in body.split('\n') {
        if let Some((start, end, _)) = task_marker(line) {
            if seen == n {
                let marker_start = line_start + start;
                let replacement = if checked { "[x]" } else { "[ ]" };
                let mut out = String::with_capacity(body.len());
                out.push_str(&body[..marker_start]);
                out.push_str(replacement);
                out.push_str(&body[marker_start + 3..]);
                return Some(out);
            }
            seen += 1;
            let _ = end;
        }
        line_start += line.len() + 1;
    }
    None
}

/// Replace the first level-one heading's text, or prepend one when absent.
pub fn replace_first_h1(body: &str, new_title: &str) -> String {
    let analysis = analyze(body);
    if let Some((start, end)) = analysis.first_h1 {
        let line_start = body[..start].rfind('\n').map_or(0, |i| i + 1);
        let mut out = String::with_capacity(body.len() + new_title.len());
        out.push_str(&body[..line_start]);
        let marker = &body[line_start..start];
        if marker.trim_start().starts_with('#') {
            out.push_str(marker);
        } else {
            out.push_str("# ");
        }
        out.push_str(new_title);
        out.push_str(&body[end..]);
        out
    } else {
        let mut out = String::with_capacity(body.len() + new_title.len() + 4);
        out.push_str("# ");
        out.push_str(new_title);
        out.push_str("\n\n");
        out.push_str(body.trim_start_matches('\n'));
        out
    }
}

/// Rewrite `[[old]]` and `[[old|label]]` targets across a document.
pub fn rewrite_wikilinks(body: &str, old_targets: &[&str], new_target: &str) -> String {
    let analysis = analyze(body);
    if analysis.links.is_empty() {
        return body.to_string();
    }
    let mut out = String::with_capacity(body.len());
    let mut last = 0usize;
    for link in analysis.links {
        let matches = old_targets.iter().any(|old| {
            link.target.eq_ignore_ascii_case(old)
                || link.target.eq_ignore_ascii_case(&format!("{old}.md"))
        });
        out.push_str(&body[last..link.start]);
        if matches {
            out.push_str("[[");
            out.push_str(new_target);
            if let Some(label) = &link.label {
                out.push('|');
                out.push_str(label);
            }
            out.push_str("]]");
        } else {
            out.push_str(&body[link.start..link.end]);
        }
        last = link.end;
    }
    out.push_str(&body[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_title_preview_links_and_tasks() {
        let text = "# Hello World\n\nA **small** [[note|linked]] body.\n\n- [ ] open\n- [x] done\n";
        let info = inspect(text, "fallback");
        assert_eq!(info.title, "Hello World");
        assert!(info.preview.contains("small linked body"));
        assert_eq!(info.links.len(), 1);
        assert_eq!(info.links[0].target, "note");
        let analysis = analyze(text);
        assert!(
            analysis
                .highlights
                .iter()
                .any(|s| s.kind == HighlightKind::Task(false))
        );
        assert!(
            analysis
                .highlights
                .iter()
                .any(|s| s.kind == HighlightKind::Task(true))
        );
        assert_eq!(analysis.first_h1, Some((2, 13)));
    }

    #[test]
    fn code_fences_do_not_create_links_or_headings() {
        let text = "# Real\n\n```md\n# Not a title\n[[not-a-link]]\n```\n";
        let info = inspect(text, "fallback");
        assert_eq!(info.title, "Real");
        assert!(info.links.is_empty());
        assert!(analyze(text).fills.iter().any(|f| f.kind == FillKind::Code));
    }

    #[test]
    fn toggles_a_task_marker_in_place() {
        let body = "- [ ] write\n";
        let start = body.find('[').unwrap();
        let toggled = toggle_task(body, start).unwrap();
        assert_eq!(toggled, "- [x] write\n");
        let back = toggle_task(&toggled, start).unwrap();
        assert_eq!(back, body);
    }

    #[test]
    fn toggles_the_nth_task() {
        let body = "- [ ] one\n- [x] two\n- [ ] three\n";
        assert_eq!(
            toggle_task_nth(body, 1, false).unwrap(),
            "- [ ] one\n- [ ] two\n- [ ] three\n"
        );
        assert_eq!(
            toggle_task_nth(body, 2, true).unwrap(),
            "- [ ] one\n- [x] two\n- [x] three\n"
        );
        assert!(toggle_task_nth(body, 9, true).is_none());
    }

    #[test]
    fn rewrites_link_targets_and_preserves_labels() {
        let body = "A [[old]] and [[old|label]] and [[other]].\n";
        let out = rewrite_wikilinks(body, &["old"], "new");
        assert_eq!(out, "A [[new]] and [[new|label]] and [[other]].\n");
    }

    #[test]
    fn detects_an_unfinished_wikilink_query() {
        let text = "Look at [[key";
        let (start, query) = wikilink_query(text, text.len()).unwrap();
        assert_eq!(start, 8);
        assert_eq!(query, "key");
        assert!(wikilink_query("[[done]]", 8).is_none());
    }
}
