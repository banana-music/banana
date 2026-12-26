//! A build without Listen together has no Mash: nothing is signalled, sent or shown.

use std::time::Instant;

use serde::Serialize;

#[derive(Serialize)]
pub struct Status<'a>(#[serde(skip)] std::marker::PhantomData<&'a ()>);

#[expect(dead_code, reason = "the same calls as with Mash, never made here")]
pub enum Call {
    Open(String),
    Close,
    Invite(String),
    TakeBack(String),
}

#[derive(Debug, Default)]
pub struct Mash {
    pub popup: bool,
}

impl Mash {
    pub fn reset(&mut self) {}
    pub fn next_call(&mut self, _handle: &str, _now: Instant) -> Option<Call> {
        None
    }
    pub fn due(&self, _now: Instant) -> Option<Instant> {
        None
    }
    pub fn opened(&mut self, _status: u16, _body: &str, _me: &str, _busy: bool, _now: Instant) {}
    pub fn take_online(&mut self, _value: &serde_json::Value) {}
    pub fn forget_online(&mut self) {}
    pub fn want(&mut self, _handle: String, _now: Instant) -> bool {
        false
    }
    pub fn join(&mut self, _id: &str, _now: Instant) {}
    pub fn invite_failed(&mut self) {}
    pub fn not_now(&mut self, _id: &str, _now: Instant) {}
    pub fn pictures(&mut self) -> impl Iterator<Item = &mut super::friends::Picture> {
        std::iter::empty()
    }
    pub fn close_call(&mut self) -> Option<Call> {
        None
    }
    pub fn status(&self, _fresh: bool, _now: Instant) -> Status<'_> {
        Status(std::marker::PhantomData)
    }
}
