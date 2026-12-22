use crate::{ids::EntryId, queue::Entry};
use std::collections::VecDeque;

pub const HISTORY_CAP: usize = 100;

#[derive(Debug, Default)]
pub struct History(VecDeque<Entry>);

impl History {
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn push(&mut self, entry: Entry, cap: usize) {
        self.remove(entry.id);
        self.0.push_back(entry);
        if self.0.len() > cap {
            self.0.pop_front();
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Entry> {
        self.0.iter()
    }

    pub(crate) fn last(&self) -> Option<EntryId> {
        self.0.back().map(|entry| entry.id)
    }

    pub(crate) fn pop(&mut self) -> Option<Entry> {
        self.0.pop_back()
    }

    pub(crate) fn edit<T>(&mut self, edit: impl FnOnce(&mut Vec<Entry>) -> T) -> T {
        let mut items = Vec::from(std::mem::take(&mut self.0));
        let result = edit(&mut items);
        self.0 = items.into();
        result
    }

    pub(crate) fn remove(&mut self, entry: EntryId) {
        self.0.retain(|item| item.id != entry);
    }
}
