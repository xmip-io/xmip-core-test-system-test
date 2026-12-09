//! The System Tests' one error: what a step could not do, in the words the
//! roll, its audit and its tests read. Its text is the text the crate said
//! before it was a type, byte for byte (the operation redo, 2026-12-09).

use std::any::Any;
use std::fmt;

/// A cause of any owner: an `io::Error`, a TOML error, another [`Error`], or
/// the text another owner's crate says.
pub type Source = Box<dyn std::error::Error + Send + Sync>;

/// What a step of the System Tests could not do.
#[derive(Debug)]
pub enum Error {
    /// Refused (ADR-0055), or a step the run cannot take, said whole as a
    /// person reads it: what was wrong, and what would be right.
    Refused(String),
    /// What another owner's crate said, in its words: its public error is
    /// still text (node, configure, runtime) until the round after the redo.
    Told(String),
    /// `at` failed for `source`'s reason, said `{at}: {source}`.
    Failed { at: String, source: Source },
    /// `source` alone, as it says itself.
    Of(Source),
}

impl Error {
    /// Refused, in `words` said whole.
    #[must_use]
    pub fn refused(words: impl Into<String>) -> Self {
        Self::Refused(words.into())
    }

    /// What another owner's crate said, in its `words`.
    #[must_use]
    pub fn told(words: impl Into<String>) -> Self {
        Self::Told(words.into())
    }

    /// `at` failed for `source`'s reason.
    #[must_use]
    pub fn failed(at: impl Into<String>, source: impl Into<Source>) -> Self {
        Self::Failed {
            at: at.into(),
            source: source.into(),
        }
    }

    /// `source` alone, as it says itself.
    #[must_use]
    pub fn of(source: impl Into<Source>) -> Self {
        Self::Of(source.into())
    }

    /// `at`'s thread panicked, said in its panic's words: a join's error,
    /// never dropped unread.
    #[must_use]
    pub fn panicked(at: impl Into<String>, payload: &(dyn Any + Send)) -> Self {
        Self::failed(at, words(payload).unwrap_or("a panic that said no words"))
    }
}

/// The words a panic said: its payload's `&str` or `String`, `None` where it
/// said none. The one reading of a panic's words in the crate.
#[must_use]
pub(crate) fn words(payload: &(dyn Any + Send)) -> Option<&str> {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(words) | Self::Told(words) => formatter.write_str(words),
            Self::Failed { at, source } => write!(formatter, "{at}: {source}"),
            Self::Of(source) => write!(formatter, "{source}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Failed { source, .. } | Self::Of(source) => Some(source.as_ref()),
            Self::Refused(_) | Self::Told(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_says_the_words_it_said_as_text() {
        let missing = std::io::Error::new(std::io::ErrorKind::NotFound, "no such file");
        assert_eq!(
            Error::refused("REFUSED: no sender").to_string(),
            "REFUSED: no sender"
        );
        assert_eq!(Error::told("node says no").to_string(), "node says no");
        assert_eq!(
            Error::failed("drop/sales", missing).to_string(),
            "drop/sales: no such file"
        );
        assert_eq!(Error::of("in its words").to_string(), "in its words");
        let nested = Error::of(Error::failed("a", "b"));
        assert_eq!(nested.to_string(), "a: b");
        assert!(std::error::Error::source(&nested).is_some(), "its cause");
        assert!(std::error::Error::source(&Error::refused("x")).is_none());
    }

    #[test]
    fn a_panic_is_said_in_its_words() {
        let thrown = std::thread::spawn(|| panic!("the beat broke"))
            .join()
            .expect_err("it panicked");
        assert_eq!(
            Error::panicked("the heartbeat", &*thrown).to_string(),
            "the heartbeat: the beat broke"
        );
        let owned = std::thread::spawn(|| std::panic::panic_any(String::from("owned words")))
            .join()
            .expect_err("it panicked");
        assert_eq!(
            Error::panicked("a thread", &*owned).to_string(),
            "a thread: owned words"
        );
    }
}
