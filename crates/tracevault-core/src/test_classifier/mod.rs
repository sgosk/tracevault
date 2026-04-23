//! Deterministic detection of test cases across supported languages.
//!
//! This MVP ships Python only via regex-based detection. The module is named
//! `test_classifier` for symmetry with a future phase that layers LLM-based
//! classification on top; the classification step is not implemented yet.

pub mod python;

/// Detector version embedded in canonical JSON and DB rows. Bump when detection
/// logic changes in a way that could alter output for the same source.
pub const ENGINE_VERSION: &str = "1.0.0";

/// Logical change of a single test case between two revisions of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ChangeType {
    Added,
    Modified,
    Deleted,
}

impl ChangeType {
    pub fn as_char(self) -> char {
        match self {
            ChangeType::Added => 'A',
            ChangeType::Modified => 'M',
            ChangeType::Deleted => 'D',
        }
    }
}
