//! Bounded in-memory track search. Token-prefix matching with AND semantics.

use banana_core::account::{AccountScoped, WipeReason};
use banana_core::ids::{AccountId, TrackIdentity};
use banana_core::track::TrackMeta;
use std::collections::{BTreeMap, BTreeSet};

/// Index-local document identifier. Equals insertion order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocId(u32);

impl DocId {
    /// Position of the document in insertion order, starting at zero.
    pub fn index(self) -> u32 {
        self.0
    }
}

/// One search result with its relevance score.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub doc: DocId,
    pub track: TrackMeta,
    pub score: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Field {
    Title,
    Artist,
    Album,
}

impl Field {
    fn weight(self) -> u32 {
        match self {
            Self::Title => 3,
            Self::Artist => 2,
            Self::Album => 1,
        }
    }
}

/// How many points an exact (not just prefix) token match adds.
const EXACT_MATCH_BONUS: u32 = 1;

/// Bounded in-memory search index for one account.
#[derive(Debug)]
pub struct SearchIndex {
    docs: Vec<TrackMeta>,
    seen: BTreeSet<TrackIdentity>,
    postings: Vec<(String, DocId, Field)>,
    account: AccountId,
}

impl SearchIndex {
    pub const MAX_DOCS: usize = 100_000;
    pub const MAX_QUERY_TOKENS: usize = 8;

    pub fn new(account: AccountId) -> Self {
        Self {
            docs: Vec::new(),
            seen: BTreeSet::new(),
            postings: Vec::new(),
            account,
        }
    }

    /// Ignores tracks beyond MAX_DOCS and returns how many were indexed.
    /// Duplicate identities are indexed once.
    pub fn insert_batch(&mut self, account: &AccountId, tracks: &[TrackMeta]) -> usize {
        if account != &self.account {
            return 0;
        }
        let mut added = 0usize;
        let mut new_postings: Vec<(String, DocId, Field)> = Vec::new();
        for track in tracks {
            if self.docs.len() >= Self::MAX_DOCS {
                break;
            }
            if self.seen.contains(&track.identity) {
                continue;
            }
            let doc = DocId(self.docs.len() as u32);
            self.seen.insert(track.identity.clone());
            let mut tokens = Vec::new();
            collect_tokens(track.title.as_str(), Field::Title, doc, &mut tokens);
            collect_tokens(track.artist.as_str(), Field::Artist, doc, &mut tokens);
            if let Some(album) = &track.album {
                collect_tokens(album.as_str(), Field::Album, doc, &mut tokens);
            }
            new_postings.extend(tokens);
            self.docs.push(track.clone());
            added += 1;
        }
        if !new_postings.is_empty() {
            new_postings.sort_unstable();
            new_postings.dedup();
            if self.postings.is_empty() {
                self.postings = new_postings;
            } else {
                let old = std::mem::take(&mut self.postings);
                let mut merged = Vec::with_capacity(old.len() + new_postings.len());
                let mut left = old.into_iter().peekable();
                let mut right = new_postings.into_iter().peekable();
                loop {
                    match (left.peek(), right.peek()) {
                        (Some(l), Some(r)) => {
                            if l <= r {
                                merged.extend(left.next());
                            } else {
                                merged.extend(right.next());
                            }
                        }
                        (Some(_), None) => merged.extend(left.next()),
                        (None, Some(_)) => merged.extend(right.next()),
                        (None, None) => break,
                    }
                }
                self.postings = merged;
            }
        }
        added
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        if limit == 0 || self.docs.is_empty() {
            return Vec::new();
        }
        let mut query_tokens = Vec::new();
        collect_plain_tokens(query, &mut query_tokens);
        query_tokens.truncate(Self::MAX_QUERY_TOKENS);
        if query_tokens.is_empty() {
            return Vec::new();
        }

        let per_token: Vec<BTreeMap<DocId, u32>> = query_tokens
            .iter()
            .map(|token| self.matches_for_token(token))
            .collect();
        if per_token.iter().any(BTreeMap::is_empty) {
            return Vec::new();
        }

        // Intersect starting from the smallest posting set so the maps shrink fast.
        let mut order: Vec<usize> = (0..per_token.len()).collect();
        order.sort_by_key(|&index| per_token[index].len());

        let first = &per_token[order[0]];
        let mut combined: BTreeMap<DocId, u32> = first.clone();
        for &index in &order[1..] {
            let next = &per_token[index];
            combined.retain(|doc, score| match next.get(doc) {
                Some(extra) => {
                    *score = score.saturating_add(*extra);
                    true
                }
                None => false,
            });
            if combined.is_empty() {
                return Vec::new();
            }
        }

        let mut hits: Vec<SearchHit> = combined
            .into_iter()
            .map(|(doc, score)| SearchHit {
                doc,
                track: self.docs[doc.0 as usize].clone(),
                score,
            })
            .collect();
        // Highest score first, ties by insertion order (DocId ascending).
        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.doc.cmp(&b.doc)));
        hits.truncate(limit);
        hits
    }

    pub fn len(&self) -> usize {
        self.docs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    pub fn clear(&mut self) {
        self.docs.clear();
        self.seen.clear();
        self.postings.clear();
    }

    fn matches_for_token(&self, token: &str) -> BTreeMap<DocId, u32> {
        let mut scores: BTreeMap<DocId, u32> = BTreeMap::new();
        let start = self
            .postings
            .partition_point(|(entry, _, _)| entry.as_str() < token);
        for (entry, doc, field) in &self.postings[start..] {
            if !entry.starts_with(token) {
                break;
            }
            let bonus = if entry.len() == token.len() {
                EXACT_MATCH_BONUS
            } else {
                0
            };
            let contribution = field.weight() + bonus;
            *scores.entry(*doc).or_insert(0) += contribution;
        }
        scores
    }
}

impl AccountScoped for SearchIndex {
    fn wipe_account_state(&mut self, _reason: WipeReason) {
        self.clear();
    }
}

fn collect_tokens(text: &str, field: Field, doc: DocId, out: &mut Vec<(String, DocId, Field)>) {
    for piece in text.split(|c: char| !c.is_alphanumeric()) {
        if piece.is_empty() {
            continue;
        }
        let lowered: String = piece.chars().flat_map(char::to_lowercase).collect();
        if !lowered.is_empty() {
            out.push((lowered, doc, field));
        }
    }
}

fn collect_plain_tokens(text: &str, out: &mut Vec<String>) {
    for piece in text.split(|c: char| !c.is_alphanumeric()) {
        if piece.is_empty() {
            continue;
        }
        let lowered: String = piece.chars().flat_map(char::to_lowercase).collect();
        if !lowered.is_empty() {
            out.push(lowered);
        }
    }
}
