//! Puts the parts of a `saveListenerData` document back together. One message may hold at most
//! [`banana_ipc::MAX_FRAME_BYTES`], so the page sends a long document in numbered parts.

use banana_ipc::ListenerPart;
use banana_store::MAX_LISTENER_BYTES;

/// A whole document from the page, not yet checked.
#[derive(Debug, PartialEq, Eq)]
pub struct ListenerText {
    /// The page's number for this save; the answer carries it back.
    pub save: u32,
    pub text: String,
}

/// Why the parts of a save were dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PartError {
    /// A part is missing. The page sends the document again.
    Gap,
    TooLarge,
}

#[derive(Debug, Default)]
pub(crate) struct Inbox {
    /// The save being received: its number, the parts it has, the next one and the text so far.
    open: Option<(u32, u16, u16, String)>,
    ready: Option<ListenerText>,
}

impl Inbox {
    /// Adds one part. A newer save replaces an unfinished one; the parts of a dropped save are ignored.
    pub(crate) fn add(&mut self, part: ListenerPart) -> Result<(), PartError> {
        if part.part == 0 {
            self.open = Some((part.save, part.parts, 0, String::new()));
        }
        let Some((save, parts, next, text)) = &mut self.open else {
            return Ok(());
        };
        if (part.save, part.parts, part.part) != (*save, *parts, *next) {
            self.open = None;
            return Err(PartError::Gap);
        }
        if text.len() + part.text.len() > MAX_LISTENER_BYTES {
            self.open = None;
            return Err(PartError::TooLarge);
        }
        text.push_str(&part.text);
        *next += 1;
        if next == parts {
            let save = *save;
            let text = std::mem::take(text);
            self.open = None;
            self.ready = Some(ListenerText { save, text });
        }
        Ok(())
    }

    /// The newest complete document, once.
    pub(crate) fn take(&mut self) -> Option<ListenerText> {
        self.ready.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(save: u32, part: u16, parts: u16, text: &str) -> ListenerPart {
        ListenerPart {
            save,
            part,
            parts,
            text: text.into(),
        }
    }

    #[test]
    fn parts_join_in_order_and_a_gap_drops_the_save() {
        let mut inbox = Inbox::default();
        inbox.add(part(1, 0, 2, "{\"a\"")).unwrap();
        assert_eq!(inbox.take(), None);
        inbox.add(part(1, 1, 2, ":1}")).unwrap();
        assert_eq!(
            inbox.take(),
            Some(ListenerText {
                save: 1,
                text: "{\"a\":1}".into()
            })
        );
        assert_eq!(inbox.take(), None);

        inbox.add(part(2, 0, 3, "a")).unwrap();
        assert_eq!(inbox.add(part(2, 2, 3, "c")), Err(PartError::Gap));
        // Late parts of the dropped save are ignored and the next save starts clean.
        inbox.add(part(2, 1, 3, "b")).unwrap();
        inbox.add(part(3, 0, 1, "{}")).unwrap();
        assert_eq!(inbox.take().unwrap().save, 3);
    }

    #[test]
    fn a_page_that_starts_over_replaces_an_unfinished_save() {
        let mut inbox = Inbox::default();
        inbox.add(part(9, 0, 2, "old")).unwrap();
        inbox.add(part(1, 0, 1, "{}")).unwrap();
        assert_eq!(inbox.take().unwrap().text, "{}");
    }

    #[test]
    fn a_document_over_the_cap_is_dropped_while_it_arrives() {
        let mut inbox = Inbox::default();
        let half = "a".repeat(MAX_LISTENER_BYTES / 2 + 1);
        inbox.add(part(1, 0, 2, &half)).unwrap();
        assert_eq!(inbox.add(part(1, 1, 2, &half)), Err(PartError::TooLarge));
        assert_eq!(inbox.take(), None);
    }
}
