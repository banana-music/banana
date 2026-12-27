//! Bounded in-memory track search. Token-prefix matching with AND semantics.

use banana_core::account::{AccountScoped, WipeReason};
use banana_core::ids::{AccountId, TrackIdentity};
use banana_core::track::TrackMeta;
use std::borrow::Borrow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::sync::Arc;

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
    pub track: Arc<TrackMeta>,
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

/// A track found by its identity, without a second copy of it.
#[derive(Debug)]
struct ByIdentity(Arc<TrackMeta>);

impl Borrow<TrackIdentity> for ByIdentity {
    fn borrow(&self) -> &TrackIdentity {
        &self.0.identity
    }
}

impl PartialEq for ByIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.0.identity == other.0.identity
    }
}

impl Eq for ByIdentity {}

impl PartialOrd for ByIdentity {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ByIdentity {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.identity.cmp(&other.0.identity)
    }
}

/// Bounded in-memory search index for one account.
#[derive(Debug)]
pub struct SearchIndex {
    docs: Vec<Arc<TrackMeta>>,
    seen: BTreeSet<ByIdentity>,
    /// Every word once, with the tracks it is in, in insertion order.
    postings: BTreeMap<Box<str>, Vec<(DocId, Field)>>,
    account: AccountId,
}

impl SearchIndex {
    pub const MAX_DOCS: usize = 100_000;
    pub const MAX_QUERY_TOKENS: usize = 8;

    pub fn new(account: AccountId) -> Self {
        Self {
            docs: Vec::new(),
            seen: BTreeSet::new(),
            postings: BTreeMap::new(),
            account,
        }
    }

    /// Ignores tracks beyond MAX_DOCS and returns how many were indexed.
    /// Duplicate identities are indexed once.
    pub fn insert_batch(&mut self, account: &AccountId, tracks: &[TrackMeta]) -> usize {
        self.insert_shared(account, tracks.iter().cloned().map(Arc::new))
    }

    /// [`Self::insert_batch`] for tracks the caller keeps too, so both hold the same ones.
    pub fn insert_shared(
        &mut self,
        account: &AccountId,
        tracks: impl IntoIterator<Item = Arc<TrackMeta>>,
    ) -> usize {
        if account != &self.account {
            return 0;
        }
        let mut added = 0usize;
        for track in tracks {
            if self.docs.len() >= Self::MAX_DOCS {
                break;
            }
            if self.seen.contains(&track.identity) {
                continue;
            }
            let doc = DocId(self.docs.len() as u32);
            self.seen.insert(ByIdentity(Arc::clone(&track)));
            self.add_words(track.title.as_str(), Field::Title, doc);
            self.add_words(track.artist.as_str(), Field::Artist, doc);
            if let Some(album) = &track.album {
                self.add_words(album.as_str(), Field::Album, doc);
            }
            self.docs.push(track);
            added += 1;
        }
        added
    }

    fn add_words(&mut self, text: &str, field: Field, doc: DocId) {
        for word in words(text) {
            if let Some(found) = self.postings.get_mut(word.as_str()) {
                // A word twice in one field counts once.
                if found.last() != Some(&(doc, field)) {
                    found.push((doc, field));
                }
            } else {
                self.postings
                    .insert(word.into_boxed_str(), vec![(doc, field)]);
            }
        }
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        if limit == 0 || self.docs.is_empty() {
            return Vec::new();
        }
        let query_tokens: Vec<String> = words(query).take(Self::MAX_QUERY_TOKENS).collect();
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
                track: Arc::clone(&self.docs[doc.0 as usize]),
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
        let from = (Bound::Included(token), Bound::Unbounded);
        for (entry, found) in self.postings.range::<str, _>(from) {
            if !entry.starts_with(token) {
                break;
            }
            let bonus = if entry.len() == token.len() {
                EXACT_MATCH_BONUS
            } else {
                0
            };
            for (doc, field) in found {
                *scores.entry(*doc).or_insert(0) += field.weight() + bonus;
            }
        }
        scores
    }
}

impl AccountScoped for SearchIndex {
    fn wipe_account_state(&mut self, _reason: WipeReason) {
        self.clear();
    }
}

/// The words of a text in lower case.
fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .map(|piece| piece.chars().flat_map(char::to_lowercase).collect())
        .filter(|word: &String| !word.is_empty())
}
