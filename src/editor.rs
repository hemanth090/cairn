//! Editor model: the real Markdown source buffer plus the derived syntax paint.

use rune::{Color, El, LineFill, Mark, MarkRange, Span, TextEdit};
use rune_kit::Kit;

use crate::markdown::{self, FillKind, HighlightKind, MarkdownInfo};
use crate::model::{Note, NoteId, SaveState};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WikiSuggestion {
    Note { id: NoteId, title: String },
    Create { title: String },
}

#[derive(Clone, Debug)]
pub struct WikiPopup {
    pub start: usize,
    pub query: String,
    pub selected: usize,
    pub suggestions: Vec<WikiSuggestion>,
}

pub struct EditorState {
    pub edit: TextEdit,
    pub note: Option<NoteId>,
    pub spans: Vec<Span>,
    pub strikes: Vec<(usize, usize, Option<Color>)>,
    pub fills: Vec<LineFill>,
    pub words: usize,
    pub chars: usize,
    pub save: SaveState,
    pub popup: Option<WikiPopup>,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            edit: TextEdit::new(""),
            note: None,
            spans: Vec::new(),
            strikes: Vec::new(),
            fills: Vec::new(),
            words: 0,
            chars: 0,
            save: SaveState::Clean,
            popup: None,
        }
    }
}

impl EditorState {
    pub fn load(&mut self, note: &Note, k: &Kit) {
        self.edit = TextEdit::new(note.body.clone());
        self.edit.set_caret(note.body.len());
        self.note = Some(note.id.clone());
        self.popup = None;
        self.refresh(&note.body, k);
    }

    pub fn refresh(&mut self, text: &str, k: &Kit) {
        let fallback = self
            .note
            .as_ref()
            .map(|id| id.fallback_title())
            .unwrap_or_else(|| "Untitled".to_string());
        let info = markdown::inspect(text, &fallback);
        self.apply_info(text, &info, k);
    }

    /// Apply an analysis already computed by the caller (one pass per keystroke).
    pub fn apply_info(&mut self, text: &str, info: &MarkdownInfo, k: &Kit) {
        self.words = info.words;
        self.chars = info.chars;
        self.spans = paint_spans(&info.analysis.highlights, k);
        self.fills = info
            .analysis
            .fills
            .iter()
            .map(|fill| match fill.kind {
                FillKind::Code => LineFill::new(fill.start, fill.end)
                    .bg(k.c.layer_02)
                    .radius(k.radius.sm),
                FillKind::Quote => LineFill::new(fill.start, fill.end)
                    .bg(k.c.layer_02)
                    .radius(k.radius.sm),
            })
            .collect();
        self.strikes = info
            .analysis
            .highlights
            .iter()
            .filter(|span| span.kind == HighlightKind::Strike)
            .map(|span| (span.start, span.end, Some(k.c.text_faint)))
            .collect();

        let mut marks = Vec::new();
        for link in &info.analysis.links {
            marks.push(MarkRange::new(
                link.start..link.end,
                Mark::Pill(format!("wiki:{}", link.target)),
            ));
        }
        for (line_start, line) in markdown::line_ranges(text) {
            if let Some((start, end, checked)) = markdown::task_marker(line) {
                marks.push(MarkRange::new(
                    line_start + start..line_start + end,
                    Mark::Pill(format!("task:{}:{}", line_start + start, u8::from(checked))),
                ));
            }
        }
        self.edit.set_marks(marks);
    }

    pub fn replace_with_info(&mut self, text: String, info: &MarkdownInfo, k: &Kit) {
        let caret = self.edit.focus.min(text.len());
        self.edit.replace_text(text);
        self.edit.set_caret(caret.min(self.edit.text.len()));
        let snapshot = self.edit.text.clone();
        self.apply_info(&snapshot, info, k);
    }

    pub fn toggle_task(&mut self, marker_start: usize) -> bool {
        let Some(body) = markdown::toggle_task(&self.edit.text, marker_start) else {
            return false;
        };
        let replacement = &body[marker_start..marker_start + 3];
        let (anchor, focus) = self.edit.range();
        self.edit.set_selection(marker_start, marker_start + 3);
        self.edit.insert(replacement);
        let len = self.edit.text.len();
        self.edit.set_selection(anchor.min(len), focus.min(len));
        true
    }

    pub fn insert_wikilink(&mut self, start: usize, caret: usize, target: &str) {
        let label = format!("[[{target}]]");
        self.edit
            .replace_with_pill(start..caret, format!("wiki:{target}"), &label);
    }
}

fn heading_metrics(level: u8) -> (f32, f32) {
    match level {
        1 => (25.0, 640.0),
        2 => (20.0, 630.0),
        3 => (17.0, 620.0),
        4 => (15.0, 610.0),
        5 => (14.0, 600.0),
        _ => (13.0, 600.0),
    }
}

fn paint_spans(highlights: &[markdown::HighlightSpan], k: &Kit) -> Vec<Span> {
    let mut spans = Vec::with_capacity(highlights.len());
    for span in highlights {
        let mut paint = Span::new(span.start, span.end);
        match span.kind {
            HighlightKind::Heading(level) => {
                let (size, weight) = heading_metrics(level);
                paint = paint.size(size).weight(weight).color(k.c.text_base);
            }
            HighlightKind::HeadingMarker(level) => {
                let (size, weight) = heading_metrics(level);
                paint = paint.size(size).weight(weight).color(k.c.text_muted);
            }
            HighlightKind::Strong => {
                paint = paint.weight(620.0).color(k.c.text_base);
            }
            HighlightKind::Emphasis => {
                paint = paint.italic().color(k.c.text_base);
            }
            HighlightKind::Strike => {
                paint = paint.color(k.c.text_faint);
            }
            HighlightKind::InlineCode => {
                paint = paint
                    .mono()
                    .size((k.ty.mono.size * 0.98).max(10.0))
                    .color(k.c.text_base)
                    .bg(if k.dark { k.c.layer_03 } else { k.c.layer_04 }, 3.5);
            }
            HighlightKind::Code => {
                paint = paint
                    .mono()
                    .size((k.ty.mono.size).max(10.0))
                    .color(k.c.text_muted);
            }
            HighlightKind::Quote => {
                paint = paint.color(k.c.text_muted);
            }
            HighlightKind::ListMarker => {
                paint = paint.color(k.c.text_muted).weight(520.0);
            }
            HighlightKind::Task(checked) => {
                paint = paint.mono().size(12.0).weight(520.0).color(if checked {
                    k.c.text_muted
                } else {
                    k.c.text_accent
                });
            }
            HighlightKind::WikiLink => {
                paint = paint.color(k.c.text_accent).underline(k.c.text_accent);
            }
            HighlightKind::Link => {
                paint = paint.color(k.c.text_accent).underline(k.c.text_accent);
            }
            HighlightKind::Fence => {
                paint = paint.mono().color(k.c.text_muted);
            }
            HighlightKind::Comment => {
                paint = paint.color(k.c.text_muted).italic();
            }
        }
        spans.push(paint);
    }
    spans
}

/// The raw text field, before app-bound handlers are attached by the workspace.
pub fn input(editor: &EditorState, k: &Kit) -> El {
    let task_bg = k.c.layer_02;
    let task_fg = k.c.text_accent;
    let task_done = k.c.text_muted;
    let task_ring = k.c.border_strong;
    let wiki = k.c.text_accent;

    rune::text_input(&editor.edit, k.ty.body)
        .key("editor-input")
        .label("Note body")
        .w_full()
        .min_h(420.0)
        .wrap_anywhere()
        .color(k.c.text_base)
        .caret(k.c.text_accent, k.selection())
        .spans(editor.spans.clone())
        .line_fills(editor.fills.clone())
        .strikes(editor.strikes.clone())
        .pill_style(move |id| {
            if id.starts_with("task:") {
                let checked = id
                    .rsplit(':')
                    .next()
                    .and_then(|v| v.parse::<u8>().ok())
                    .unwrap_or(0)
                    == 1;
                rune::PillStyle::new()
                    .bg(task_bg)
                    .fg(if checked { task_done } else { task_fg })
                    .ring(task_ring, 1.0)
                    .radius(3.0)
                    .pad_x(3.0)
                    .margin_x(2.0)
            } else {
                rune::PillStyle::new()
                    .bg(Color::TRANSPARENT)
                    .fg(wiki)
                    .pad_x(0.0)
                    .margin_x(0.0)
            }
        })
}
