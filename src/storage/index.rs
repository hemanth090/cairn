//! Incremental full-text index. Updating one note only touches its own tokens.

use std::collections::{HashMap, HashSet};

use crate::model::{Note, NoteId};

#[derive(Default)]
struct Document {
    title_lower: String,
    body_lower: String,
    tokens: HashSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub id: NoteId,
    pub score: i32,
}

#[derive(Default)]
pub struct SearchIndex {
    docs: HashMap<NoteId, Document>,
    postings: HashMap<String, HashSet<NoteId>>,
}

impl SearchIndex {
    pub fn build(notes: &std::collections::BTreeMap<NoteId, Note>) -> Self {
        let mut index = SearchIndex::default();
        for note in notes.values() {
            index.upsert(note);
        }
        index
    }

    pub fn upsert(&mut self, note: &Note) {
        self.remove(&note.id);
        let tokens = tokenize(&note.title, 2)
            .into_iter()
            .chain(tokenize(&note.body, 1))
            .collect::<HashSet<_>>();
        for token in &tokens {
            self.postings
                .entry(token.clone())
                .or_default()
                .insert(note.id.clone());
        }
        self.docs.insert(
            note.id.clone(),
            Document {
                title_lower: note.title.to_lowercase(),
                body_lower: note.body.to_lowercase(),
                tokens,
            },
        );
    }

    pub fn remove(&mut self, id: &NoteId) {
        let Some(doc) = self.docs.remove(id) else {
            return;
        };
        for token in doc.tokens {
            if let Some(ids) = self.postings.get_mut(&token) {
                ids.remove(id);
                if ids.is_empty() {
                    self.postings.remove(&token);
                }
            }
        }
    }

    /// Ranked matches. An empty query returns no hits; callers show the normal note order.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let query_tokens = tokenize(&query, 1);
        let mut hits = Vec::new();

        for (id, doc) in &self.docs {
            let mut score = 0i32;
            if doc.title_lower == query {
                score = score.max(1400);
            } else if doc.title_lower.starts_with(&query) {
                score = score.max(1100);
            } else if doc.title_lower.contains(&query) {
                score = score.max(900);
            }

            if !query_tokens.is_empty() {
                let mut title_matches = 0;
                let mut body_matches = 0;
                for token in &query_tokens {
                    if doc.tokens.contains(token) {
                        if doc.title_lower.contains(token) {
                            title_matches += 1;
                        } else {
                            body_matches += 1;
                        }
                    }
                }
                if title_matches == query_tokens.len() {
                    score = score.max(700 + (title_matches as i32 * 20));
                } else if title_matches + body_matches == query_tokens.len() {
                    score = score.max(420 + (body_matches as i32 * 10));
                } else if body_matches > 0 {
                    score = score.max(160 + (body_matches as i32 * 10));
                }
            }

            if doc.body_lower.contains(&query) {
                score = score.max(260);
            }
            if score == 0 && fuzzy_subsequence(&query, &doc.title_lower) {
                score = 90;
            }
            if score > 0 {
                hits.push(SearchHit {
                    id: id.clone(),
                    score,
                });
            }
        }

        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
        hits.truncate(limit);
        hits
    }
}

fn tokenize(text: &str, min_len: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                current.push(lower);
            }
        } else if !current.is_empty() {
            push_token(&mut out, &current, min_len);
            current.clear();
        }
    }
    if !current.is_empty() {
        push_token(&mut out, &current, min_len);
    }
    out
}

fn push_token(out: &mut Vec<String>, token: &str, min_len: usize) {
    if token.chars().count() >= min_len {
        out.push(token.to_owned());
    }
}

pub fn fuzzy_subsequence(query: &str, text: &str) -> bool {
    let mut chars = text.chars();
    query
        .chars()
        .filter(|c| !c.is_whitespace())
        .all(|needle| chars.any(|c| c == needle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::time::SystemTime;

    fn note(title: &str, body: &str) -> Note {
        Note::parse(
            NoteId::new(title.to_lowercase().replace(' ', "-")),
            PathBuf::from("x.md"),
            format!("# {title}\n\n{body}"),
            SystemTime::now(),
        )
    }

    #[test]
    fn title_matches_rank_above_body_matches() {
        let mut notes = BTreeMap::new();
        let a = note("Spatial canvas", "drawing notes and links");
        let b = note("Keyboard shortcuts", "the canvas opens with cmd+e");
        notes.insert(a.id.clone(), a);
        notes.insert(b.id.clone(), b);
        let index = SearchIndex::build(&notes);
        let hits = index.search("canvas", 10);
        assert_eq!(hits[0].id.as_str(), "spatial-canvas");
        assert!(hits.iter().any(|h| h.id.as_str() == "keyboard-shortcuts"));
    }

    #[test]
    fn updates_replace_stale_tokens() {
        let mut notes = BTreeMap::new();
        let mut a = note("Alpha", "first body");
        notes.insert(a.id.clone(), a.clone());
        let mut index = SearchIndex::build(&notes);
        a.body = "# Alpha\n\nsecond body".into();
        a.refresh();
        index.upsert(&a);
        assert!(index.search("first", 10).is_empty());
        assert_eq!(index.search("second", 10).len(), 1);
    }
}
