//! Deterministic library loader state machine. It never performs I/O itself:
//! `poll` says what to fetch or wait for, and `on_page` consumes the result.

use crate::{ApiError, Page, PageCursor};
use banana_core::account::{AccountScoped, WipeReason};
use banana_core::ids::AccountId;
use banana_core::track::TrackMeta;

/// Retry backoff ceiling for rate limited responses, in milliseconds.
pub const MAX_RETRY_AFTER_MS: u64 = 300_000;
/// Backoff ceiling for other retryable failures, in milliseconds.
pub const MAX_BACKOFF_MS: u64 = 60_000;
/// First backoff step for exponential retry, in milliseconds.
pub const BASE_BACKOFF_MS: u64 = 1_000;

/// Lifecycle state of a library load.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoaderState {
    Idle,
    Running,
    Paused,
    Backoff { until_ms: u64 },
    Done,
    Cancelled,
    Failed(ApiError),
}

/// What the caller should do next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoaderAction {
    Fetch {
        cursor: Option<PageCursor>,
        limit: u16,
    },
    WaitUntil {
        now_ms: u64,
    },
    Nothing,
}

/// Paged loader for the listener's library songs.
#[derive(Debug)]
pub struct LibraryLoader {
    account: AccountId,
    state: LoaderState,
    cursor: Option<PageCursor>,
    attempts: u32,
    loaded: usize,
    in_flight: bool,
    paused_backoff_until: Option<u64>,
}

impl LibraryLoader {
    pub const PAGE_LIMIT: u16 = 100;
    pub const MAX_RETRIES: u32 = 6;

    pub fn new(account: AccountId) -> Self {
        Self {
            account,
            state: LoaderState::Idle,
            cursor: None,
            attempts: 0,
            loaded: 0,
            in_flight: false,
            paused_backoff_until: None,
        }
    }

    pub fn start(&mut self) {
        if matches!(
            self.state,
            LoaderState::Idle | LoaderState::Cancelled | LoaderState::Failed(_) | LoaderState::Done
        ) {
            self.state = LoaderState::Running;
            self.cursor = None;
            self.attempts = 0;
            self.loaded = 0;
            self.in_flight = false;
            self.paused_backoff_until = None;
        }
    }

    pub fn pause(&mut self) {
        match self.state {
            LoaderState::Running => {
                self.paused_backoff_until = None;
                self.state = LoaderState::Paused;
            }
            LoaderState::Backoff { until_ms } => {
                self.paused_backoff_until = Some(until_ms);
                self.state = LoaderState::Paused;
            }
            _ => {}
        }
    }

    pub fn resume(&mut self) {
        if self.state == LoaderState::Paused {
            self.state = match self.paused_backoff_until.take() {
                Some(until_ms) => LoaderState::Backoff { until_ms },
                None => LoaderState::Running,
            };
        }
    }

    pub fn cancel(&mut self) {
        if !matches!(self.state, LoaderState::Done) {
            self.state = LoaderState::Cancelled;
        }
        self.in_flight = false;
        self.paused_backoff_until = None;
    }

    pub fn state(&self) -> &LoaderState {
        &self.state
    }

    pub fn loaded(&self) -> usize {
        self.loaded
    }

    /// What to do now. Never more than one Fetch in flight.
    pub fn poll(&mut self, now_ms: u64) -> LoaderAction {
        match &self.state {
            LoaderState::Backoff { until_ms } => {
                if now_ms >= *until_ms {
                    self.state = LoaderState::Running;
                    self.paused_backoff_until = None;
                    self.fetch_action()
                } else {
                    LoaderAction::WaitUntil { now_ms: *until_ms }
                }
            }
            LoaderState::Running => self.fetch_action(),
            LoaderState::Idle
            | LoaderState::Paused
            | LoaderState::Done
            | LoaderState::Cancelled
            | LoaderState::Failed(_) => LoaderAction::Nothing,
        }
    }

    fn fetch_action(&mut self) -> LoaderAction {
        if self.in_flight {
            return LoaderAction::Nothing;
        }
        self.in_flight = true;
        LoaderAction::Fetch {
            cursor: self.cursor.clone(),
            limit: Self::PAGE_LIMIT,
        }
    }

    /// Pages for another account (after a switch) are discarded and return None.
    pub fn on_page(
        &mut self,
        account: &AccountId,
        result: Result<Page<TrackMeta>, ApiError>,
        now_ms: u64,
    ) -> Option<Vec<TrackMeta>> {
        if account != &self.account {
            return None;
        }
        if matches!(
            self.state,
            LoaderState::Idle | LoaderState::Done | LoaderState::Cancelled | LoaderState::Failed(_)
        ) {
            return None;
        }
        self.in_flight = false;

        match result {
            Ok(page) => {
                self.attempts = 0;
                self.loaded = self.loaded.saturating_add(page.items.len());
                self.cursor = page.next;
                self.state = if self.cursor.is_none() {
                    self.paused_backoff_until = None;
                    LoaderState::Done
                } else if self.state == LoaderState::Paused {
                    LoaderState::Paused
                } else {
                    LoaderState::Running
                };
                Some(page.items)
            }
            Err(error) => {
                self.paused_backoff_until = None;
                match error {
                    ApiError::RateLimited { retry_after_ms } => {
                        self.attempts = self.attempts.saturating_add(1);
                        if self.attempts > Self::MAX_RETRIES {
                            self.state = LoaderState::Failed(error);
                        } else {
                            let delay = match retry_after_ms {
                                Some(ms) => ms.min(MAX_RETRY_AFTER_MS),
                                None => exponential_backoff(self.attempts),
                            };
                            self.back_off(now_ms.saturating_add(delay));
                        }
                    }
                    ApiError::Server { .. } => {
                        self.attempts = self.attempts.saturating_add(1);
                        if self.attempts > Self::MAX_RETRIES {
                            self.state = LoaderState::Failed(error);
                        } else {
                            self.back_off(
                                now_ms.saturating_add(exponential_backoff(self.attempts)),
                            );
                        }
                    }
                    ApiError::Unauthorized | ApiError::Forbidden => {
                        self.state = LoaderState::Failed(error);
                    }
                    ApiError::NotFound
                    | ApiError::MissingIdentity
                    | ApiError::Decode
                    | ApiError::Offline
                    | ApiError::Cancelled => {
                        self.state = LoaderState::Failed(error);
                    }
                }
                None
            }
        }
    }

    fn back_off(&mut self, until_ms: u64) {
        if self.state == LoaderState::Paused {
            self.paused_backoff_until = Some(until_ms);
        } else {
            self.state = LoaderState::Backoff { until_ms };
        }
    }
}

/// `1000 * 2^(attempt - 1)` milliseconds, capped at one minute, no jitter.
fn exponential_backoff(attempt: u32) -> u64 {
    let exponent = attempt.saturating_sub(1);
    if exponent >= 6 {
        MAX_BACKOFF_MS
    } else {
        BASE_BACKOFF_MS
            .saturating_mul(1u64 << exponent)
            .min(MAX_BACKOFF_MS)
    }
}

impl AccountScoped for LibraryLoader {
    fn wipe_account_state(&mut self, _reason: WipeReason) {
        self.cancel();
    }
}
