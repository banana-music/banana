//! The router's side of add-ons. The router does no I/O and starts nothing: it only checks that the desktop has an
//! add-on supervisor, then queues the page's requests for it. The desktop takes them with
//! [`crate::Router::take_addon_requests`] and answers with `addons` and `providerSearchResults` itself.

/// One page request for the add-on supervisor, in the order the page sent them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddonRequest {
    /// Search `source` for `query`. The answer is a `providerSearchResults` with `query_id`.
    Search {
        query_id: u32,
        source: String,
        query: String,
    },
    /// Turn an add-on on or off.
    SetEnabled { id: String, enabled: bool },
    /// Install an official add-on, or update it to its newest release.
    Install { id: String },
    /// Remove an installed add-on and its data.
    Uninstall { id: String },
    /// Sign in to, or out of, a running add-on's account. Signing out also cancels a waiting sign-in.
    Account { id: String, sign_in: bool },
    /// Open the sign-in link a running add-on gave.
    OpenSignIn { id: String },
    /// Settings opened: look for added or removed add-ons and send the list.
    Refresh,
}

#[derive(Debug, Default)]
pub(crate) struct Addons {
    /// The desktop runs a supervisor. Without one both add-on ops are refused, and Settings asks for nothing.
    pub(crate) enabled: bool,
    pub(crate) requests: Vec<AddonRequest>,
}
