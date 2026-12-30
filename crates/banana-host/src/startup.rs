//! Whether the system opens Banana when the user signs in. The router never touches the system: the desktop shell hands it a
//! [`StartupRegistration`], and tests hand it a fake, so a test can never register Banana on the machine that runs it.

use std::io;

/// The system's own "open at sign in" entry for this program. The system is the truth: nothing is saved in preferences, so
/// the switch always shows what the system will really do.
pub trait StartupRegistration: Send {
    /// Whether the system opens this program at sign in, read now. `None` when this PC cannot say.
    fn registered(&self) -> Option<bool>;

    /// Turns the entry on or off. Only the settings switch calls this.
    ///
    /// # Errors
    /// The system refused or could not be written.
    fn set(&mut self, on: bool) -> io::Result<()>;
}
