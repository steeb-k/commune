//! Small shared helpers, lifted from the application's `utils` as they are
//! needed.

use std::ops::Deref;

use crate::RUNTIME;

/// A type that should be dropped from inside the tokio runtime.
///
/// Some SDK types spawn tasks or take async locks when they drop. In the
/// application the drop could happen on the GTK thread; in the core it can
/// happen on whatever thread the FFI caller releases the last reference
/// from. Entering the runtime first keeps either case sound.
pub struct TokioDrop<T>(Option<T>);

impl<T> TokioDrop<T> {
    /// Create a new `TokioDrop` wrapping the given type.
    pub fn new(value: T) -> Self {
        Self(Some(value))
    }
}

impl<T> Deref for TokioDrop<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        self.0
            .as_ref()
            .expect("TokioDrop should always contain a value")
    }
}

impl<T> From<T> for TokioDrop<T> {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

impl<T> Drop for TokioDrop<T> {
    fn drop(&mut self) {
        let _guard = RUNTIME.enter();

        if let Some(value) = self.0.take() {
            drop(value);
        }
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for TokioDrop<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// The state of a resource that can be loaded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum LoadingState {
    /// It hasn't been loaded yet.
    #[default]
    Initial,
    /// It is currently loading.
    Loading,
    /// It has been fully loaded.
    Ready,
    /// An error occurred while loading it.
    Error,
}

/// Common extensions for mutable strings.
///
/// The portable subset of the application's `utils::string::StrMutExt` —
/// the Pango-markup half stayed behind.
pub trait StrMutExt {
    /// Remove the whitespaces at the end of the string.
    fn truncate_end_whitespaces(&mut self);

    /// Remove the NUL bytes from the string.
    ///
    /// NUL is not renderable and some platform string types would truncate
    /// at the first NUL byte.
    fn strip_nul(&mut self);

    /// Remove unnecessary or problematic characters from the string.
    fn clean_string(&mut self) {
        self.strip_nul();
        self.truncate_end_whitespaces();
    }
}

impl StrMutExt for String {
    fn truncate_end_whitespaces(&mut self) {
        if self.is_empty() {
            return;
        }

        let new_len = self
            .char_indices()
            .rfind(|(_, c)| !c.is_whitespace())
            .map(|(idx, c)| {
                // We have the position of the last non-whitespace character, so the last
                // whitespace character is the character after it.
                idx + c.len_utf8()
            })
            // 0 means that there are only whitespaces in the string.
            .unwrap_or_default();

        self.truncate(new_len);
    }

    fn strip_nul(&mut self) {
        self.retain(|c| c != '\0');
    }
}

/// Extensions to `Option<String>`.
pub trait OptionStringExt: Sized {
    /// Remove unnecessary or problematic characters from the string.
    ///
    /// If the final string is empty, replaces it with `None`.
    fn clean_string(&mut self);

    /// Remove unnecessary or problematic characters from the string.
    ///
    /// If the final string is empty, replaces it with `None`.
    #[must_use]
    fn into_clean_string(mut self) -> Self {
        self.clean_string();
        self
    }
}

impl OptionStringExt for Option<String> {
    fn clean_string(&mut self) {
        self.take_if(|s| {
            s.clean_string();
            s.is_empty()
        });
    }
}

/// A byte count in decimal units, as `glib::format_size` renders it.
///
/// The core's English fallback for an embedder without a formatter of its
/// own; the application uses `GLib`'s, which agrees on the units.
#[must_use]
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "kB", "MB", "GB", "TB"];

    #[allow(clippy::cast_precision_loss, reason = "a size, shown to one decimal")]
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }

    if unit == 0 {
        format!("{bytes} bytes")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// The most of a redaction's reason that is shown.
const REDACTION_REASON_MAX_CHARS: usize = 200;

/// The reason given with a redaction, made fit to print beside "This message
/// was removed".
///
/// The reason is text that somebody else wrote, and whoever can remove a
/// message can put anything there: so it is one line whatever it was, with
/// its control characters gone and every run of whitespace a single space,
/// and no longer than [`REDACTION_REASON_MAX_CHARS`]. `None` when nothing
/// printable is left.
pub fn redaction_reason_for_display(reason: &str) -> Option<String> {
    let cleaned = reason
        .chars()
        .map(|c| {
            if c.is_whitespace() || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect::<String>();
    let mut words = cleaned.split(' ').filter(|word| !word.is_empty());

    let mut line = String::from(words.next()?);
    for word in words {
        line.push(' ');
        line.push_str(word);
    }

    if line.chars().count() > REDACTION_REASON_MAX_CHARS {
        line = line.chars().take(REDACTION_REASON_MAX_CHARS).collect();
        line.truncate(line.trim_end().len());
        line.push('…');
    }

    Some(line)
}

#[cfg(test)]
mod redaction_reason_tests {
    use super::{REDACTION_REASON_MAX_CHARS, redaction_reason_for_display};

    #[test]
    fn a_plain_reason_is_kept() {
        assert_eq!(
            redaction_reason_for_display("spam").as_deref(),
            Some("spam")
        );
    }

    #[test]
    fn nothing_printable_is_no_reason() {
        assert_eq!(redaction_reason_for_display(""), None);
        assert_eq!(redaction_reason_for_display(" \n\t\u{0} "), None);
    }

    #[test]
    fn it_is_one_line() {
        assert_eq!(
            redaction_reason_for_display("  off\ntopic,\r\n\tand   rude\u{7} ").as_deref(),
            Some("off topic, and rude")
        );
    }

    #[test]
    fn a_long_reason_is_cut() {
        let long = "é".repeat(REDACTION_REASON_MAX_CHARS + 50);
        let shown = redaction_reason_for_display(&long).expect("there is a reason");
        assert_eq!(shown.chars().count(), REDACTION_REASON_MAX_CHARS + 1);
        assert!(shown.ends_with('…'));
    }
}
