//! What the tests share.

/// Assert that an expression matches a pattern, and keep what the pattern
/// binds.
///
/// The second half is what the `assert_matches!` of the standard library does
/// not do, and what the tests are written around. It came from the
/// `assert_matches2` crate until that was deprecated.
macro_rules! assert_matches {
    ($expression:expr, $pattern:pat $(,)?) => {
        let value = $expression;
        let $pattern = value else {
            panic!(
                "match assertion failed\n pattern: `{}`\n   value: `{:?}`",
                stringify!($pattern),
                value,
            );
        };
    };
}

pub(crate) use assert_matches;
