//! How the far ends of a run end: each by the end of its input, waited for
//! and killed where it does not end ([`Externals::end`]), or, where the
//! run is dropped, told and never waited for.

use super::running::Running;
use super::{Externals, STOPPING};
use crate::Error;

impl Externals {
    /// Every far end ended by the end of its input, waited for, and killed
    /// where it did not end; one on a machine of its own ends its session
    /// with the connection. The door the proxies reach the far ends at is
    /// closed after them.
    ///
    /// # Errors
    ///
    /// Each far end that did not end and could not be killed or waited for,
    /// in words; every other is ended all the same.
    pub fn end(mut self) -> Result<(), Error> {
        self.told_to_end();
        let mut unended = Vec::new();
        for one in self.every() {
            let Some(child) = one.child.as_mut() else {
                continue;
            };
            if crate::served::exited(child, STOPPING) {
                continue;
            }
            #[expect(
                clippy::let_underscore_must_use,
                reason = "one that cannot be killed has ended already: the wait says whether it has"
            )]
            let _ = child.kill();
            if let Err(error) = child.wait() {
                unended.push(format!("{}: {error}", one.name));
            }
        }
        if unended.is_empty() {
            return Ok(());
        }
        Err(Error::refused(format!(
            "far ends not ended: {}",
            unended.join("; ")
        )))
    }

    /// Every far end's input ended, which ends it: the signal alone, never
    /// waited for.
    fn told_to_end(&mut self) {
        for one in self.every() {
            drop(one.input.take());
        }
    }

    /// Every far end: the senders, the receivers, then the proxies.
    fn every(&mut self) -> impl Iterator<Item = &mut Running> {
        let proxies = self.proxies.iter_mut().map(|(running, _)| running);
        self.senders
            .iter_mut()
            .chain(self.receivers.iter_mut())
            .chain(proxies)
    }
}

impl Drop for Externals {
    /// Every far end told to end by the end of its input, never waited for:
    /// [`Externals::end`] waits. The door the proxies reach the far ends at
    /// is closed after them, as the last of what it holds.
    fn drop(&mut self) {
        self.told_to_end();
    }
}
