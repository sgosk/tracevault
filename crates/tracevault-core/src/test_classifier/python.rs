//! Regex-based detector of Python test cases.
//!
//! Recognises three forms of test case:
//!   1. Module-level `def test_*`
//!   2. `test_*` methods of a class that inherits from `TestCase` / `unittest.TestCase`
//!   3. A function decorated with `@pytest.mark.*` (fixtures skipped)
//!
//! Detection is deterministic, does not touch the network, and happily returns
//! an empty result on malformed input so commit ingest never fails on detector
//! errors.

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;
use sha2::{Digest, Sha256};

/// One detected test case in a single file revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestCase {
    pub suite_name: Option<String>,
    pub case_name: String,
    pub start_line: u32,
    pub end_line: u32,
    pub body_hash: String,
}

/// Result of diffing two case sets for the same file path.
#[derive(Debug, Default)]
pub struct CaseDiff {
    pub added: Vec<TestCase>,
    pub modified: Vec<TestCase>,
    pub deleted: Vec<TestCase>,
}

/// Detect test cases in a Python source string. Input that doesn't look like
/// Python (or is empty) yields an empty vector.
pub fn detect_cases(source: &str) -> Vec<TestCase> {
    if source.is_empty() {
        return Vec::new();
    }

    let lines: Vec<&str> = source.split('\n').collect();
    let mask = build_code_mask(&lines);

    let mut cases: Vec<TestCase> = Vec::new();
    let mut class_stack: Vec<ClassFrame> = Vec::new();
    let mut pending_pytest_decorator: Option<u32> = None;

    for (idx, raw) in lines.iter().enumerate() {
        let line_no = (idx + 1) as u32;
        let line = raw;

        // Skip whole lines that are entirely inside a string/docstring.
        let code_visible = mask.get(idx).copied().unwrap_or(false);

        // Unwind class stack when indentation drops to or below the class indent.
        if !line.trim().is_empty() {
            let indent = leading_spaces(line);
            while let Some(top) = class_stack.last() {
                if indent <= top.indent {
                    class_stack.pop();
                } else {
                    break;
                }
            }
        }

        if !code_visible {
            continue;
        }

        // Decorator tracking: remember the line of an immediately preceding
        // `@pytest.mark.*` decorator so a subsequent `def` can be promoted to a
        // case. `@pytest.fixture` is explicitly ignored.
        if let Some(deco_match) = decorator_re().captures(line) {
            let name = deco_match.get(1).unwrap().as_str();
            if name.starts_with("pytest.mark") {
                pending_pytest_decorator = Some(line_no);
            }
            // Any other decorator doesn't clear the pending marker - multiple
            // stacked decorators still count as "decorated" for our purposes.
            continue;
        }

        if let Some(caps) = class_re().captures(line) {
            let indent = leading_spaces(line);
            let name = caps.get(1).unwrap().as_str().to_string();
            let bases = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            let is_testcase_subclass = bases
                .split(',')
                .map(|s| s.trim())
                .any(|b| b == "TestCase" || b == "unittest.TestCase");
            class_stack.push(ClassFrame {
                name,
                indent,
                is_testcase_subclass,
            });
            pending_pytest_decorator = None;
            continue;
        }

        if let Some(caps) = def_re().captures(line) {
            let indent = leading_spaces(line);
            let name = caps.get(1).unwrap().as_str().to_string();
            let starts_with_test = name.starts_with("test_");

            let in_class = class_stack
                .iter()
                .rev()
                .find(|f| indent > f.indent)
                .cloned();

            let qualifies = if starts_with_test {
                // Module-level bare `test_*` or class-method test_* in any class.
                true
            } else {
                false
            } || pending_pytest_decorator.is_some();

            if qualifies {
                // Only keep tests in a TestCase subclass if they also begin with
                // `test_`; free methods without a decorator are ignored.
                let keep = if let Some(ref frame) = in_class {
                    starts_with_test
                        && (frame.is_testcase_subclass || pending_pytest_decorator.is_some())
                } else {
                    // Module-level: needs either `test_*` prefix or a pytest
                    // decorator.
                    starts_with_test || pending_pytest_decorator.is_some()
                };

                if keep {
                    let start_line = pending_pytest_decorator.unwrap_or(line_no);
                    let end_line = find_block_end(&lines, idx, indent);
                    let body_slice = &lines[idx..=end_line as usize - 1];
                    let body_hash = compute_body_hash(body_slice);

                    cases.push(TestCase {
                        suite_name: in_class.as_ref().map(|f| f.name.clone()),
                        case_name: name,
                        start_line,
                        end_line,
                        body_hash,
                    });
                }
            }

            pending_pytest_decorator = None;
            continue;
        }

        if !line.trim().is_empty() {
            pending_pytest_decorator = None;
        }
    }

    cases
}

/// Compute a whitespace-invariant SHA-256 of a case body. Same input modulo
/// formatting produces the same hash.
pub fn compute_body_hash(lines: &[&str]) -> String {
    let mut normalized = String::new();
    for raw in lines {
        // Strip full-line comments.
        let without_comment = strip_line_comment(raw);
        // Collapse runs of whitespace to a single space and trim.
        let collapsed: String = without_comment
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if collapsed.is_empty() {
            continue;
        }
        normalized.push_str(&collapsed);
        normalized.push('\n');
    }
    let mut hasher = Sha256::new();
    hasher.update(normalized.as_bytes());
    hex::encode(hasher.finalize())
}

/// Diff two sets of cases (same file path) keyed by `(suite_name, case_name)`.
pub fn diff_cases(before: &[TestCase], after: &[TestCase]) -> CaseDiff {
    let before_map: HashMap<_, _> = before
        .iter()
        .map(|c| ((c.suite_name.clone(), c.case_name.clone()), c))
        .collect();
    let after_map: HashMap<_, _> = after
        .iter()
        .map(|c| ((c.suite_name.clone(), c.case_name.clone()), c))
        .collect();

    let mut diff = CaseDiff::default();

    for (key, case_after) in &after_map {
        match before_map.get(key) {
            None => diff.added.push((*case_after).clone()),
            Some(case_before) if case_before.body_hash != case_after.body_hash => {
                diff.modified.push((*case_after).clone());
            }
            Some(_) => {}
        }
    }

    for (key, case_before) in &before_map {
        if !after_map.contains_key(key) {
            diff.deleted.push((*case_before).clone());
        }
    }

    // Stable ordering so persistence and canonical JSON are deterministic.
    sort_cases(&mut diff.added);
    sort_cases(&mut diff.modified);
    sort_cases(&mut diff.deleted);

    diff
}

fn sort_cases(cases: &mut [TestCase]) {
    cases.sort_by(|a, b| {
        a.suite_name
            .cmp(&b.suite_name)
            .then_with(|| a.case_name.cmp(&b.case_name))
            .then_with(|| a.start_line.cmp(&b.start_line))
    });
}

#[derive(Clone)]
struct ClassFrame {
    name: String,
    indent: usize,
    is_testcase_subclass: bool,
}

fn leading_spaces(line: &str) -> usize {
    line.bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count()
}

fn find_block_end(lines: &[&str], def_idx: usize, def_indent: usize) -> u32 {
    let mut end = def_idx;
    for (idx, raw) in lines.iter().enumerate().skip(def_idx + 1) {
        if raw.trim().is_empty() {
            end = idx;
            continue;
        }
        let indent = leading_spaces(raw);
        if indent <= def_indent {
            break;
        }
        end = idx;
    }
    (end + 1) as u32
}

fn strip_line_comment(line: &str) -> &str {
    // Very simple strip: any `#` preceded only by whitespace starts a comment.
    // In-line `#` after code is left intact here; body hash normalization then
    // collapses whitespace so this is good enough for the MVP.
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        ""
    } else {
        line
    }
}

/// Build a per-line mask: `true` if the line contains any code character
/// outside of a string/docstring, `false` otherwise. Lines that are fully
/// inside a `"""..."""` or `'''...'''` block are masked out.
fn build_code_mask(lines: &[&str]) -> Vec<bool> {
    let mut mask = Vec::with_capacity(lines.len());
    let mut open_quote: Option<&'static str> = None;

    for raw in lines {
        let stripped = raw.trim_start();

        // Line that is entirely inside an open docstring.
        if let Some(q) = open_quote {
            if let Some(pos) = raw.find(q) {
                // Docstring closes on this line; whatever's after is code.
                let after = &raw[pos + q.len()..];
                open_quote = None;
                mask.push(!after.trim().is_empty());
            } else {
                mask.push(false);
            }
            continue;
        }

        // Full-line comment -> not "code" for the case-detection pass but
        // docstring tracking still needs to proceed.
        if stripped.starts_with('#') {
            mask.push(false);
            continue;
        }

        // Look for the first occurrence of triple-quote.
        let mut rest: &str = raw;
        let mut has_code_before = false;
        while let Some(pos) = rest.find("\"\"\"").or_else(|| rest.find("'''")) {
            let quote = if rest[pos..].starts_with("\"\"\"") {
                "\"\"\""
            } else {
                "'''"
            };
            let before = &rest[..pos];
            if !before.trim().is_empty() {
                has_code_before = true;
            }
            let after_open = &rest[pos + quote.len()..];
            if let Some(close) = after_open.find(quote) {
                // Docstring opens and closes on the same line.
                rest = &after_open[close + quote.len()..];
                continue;
            } else {
                // Docstring opens here and continues on following lines.
                open_quote = Some(if quote == "\"\"\"" { "\"\"\"" } else { "'''" });
                rest = "";
                break;
            }
        }

        let tail_has_code = !rest.trim().is_empty();
        mask.push(has_code_before || tail_has_code);
    }

    mask
}

fn def_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*(?:async\s+)?def\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(").unwrap())
}

fn class_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s*class\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?:\(\s*([^)]*)\))?\s*:").unwrap()
    })
}

fn decorator_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*@([A-Za-z_][A-Za-z0-9_.]*)").unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_module_level_pytest_functions() {
        let src = r#"
import pytest

def test_rejects_zero():
    assert reject(0) == False

def test_accepts_one():
    assert accept(1) == True

def helper():
    return 42
"#;
        let cases = detect_cases(src);
        assert_eq!(cases.len(), 2);
        assert_eq!(cases[0].case_name, "test_rejects_zero");
        assert_eq!(cases[0].suite_name, None);
        assert_eq!(cases[1].case_name, "test_accepts_one");
    }

    #[test]
    fn detect_unittest_class_methods() {
        let src = r#"
import unittest

class MyTests(unittest.TestCase):
    def test_one(self):
        self.assertEqual(1, 1)

    def test_two(self):
        self.assertEqual(2, 2)

    def helper(self):
        return "no"
"#;
        let cases = detect_cases(src);
        assert_eq!(cases.len(), 2);
        assert_eq!(cases[0].suite_name.as_deref(), Some("MyTests"));
        assert_eq!(cases[0].case_name, "test_one");
        assert_eq!(cases[1].case_name, "test_two");
    }

    #[test]
    fn detect_pytest_decorator_function() {
        let src = r#"
import pytest

@pytest.mark.parametrize("x", [1, 2, 3])
def check_values(x):
    assert x > 0

@pytest.fixture
def db():
    return Database()
"#;
        let cases = detect_cases(src);
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0].case_name, "check_values");
    }

    #[test]
    fn docstrings_and_comments_do_not_produce_cases() {
        let src = r#"
"""
def test_in_module_docstring():
    pass
"""

def test_real():
    """
    def test_in_docstring():
        pass
    """
    # def test_in_comment(): pass
    pass
"#;
        let cases = detect_cases(src);
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0].case_name, "test_real");
    }

    #[test]
    fn body_hash_is_whitespace_invariant() {
        let a = r#"
def test_x():
    assert   1    ==   1
"#;
        let b = r#"
def test_x():
    assert 1 == 1
"#;
        let ca = detect_cases(a);
        let cb = detect_cases(b);
        assert_eq!(ca.len(), 1);
        assert_eq!(cb.len(), 1);
        assert_eq!(ca[0].body_hash, cb[0].body_hash);
    }

    #[test]
    fn body_hash_is_comment_invariant() {
        let a = r#"
def test_x():
    # this comment is only in a
    assert 1 == 1
"#;
        let b = r#"
def test_x():
    assert 1 == 1
"#;
        let ha = detect_cases(a)[0].body_hash.clone();
        let hb = detect_cases(b)[0].body_hash.clone();
        assert_eq!(ha, hb);
    }

    #[test]
    fn diff_added_modified_deleted() {
        let before = r#"
def test_a():
    assert 1 == 1

def test_b():
    assert 2 == 2
"#;
        let after = r#"
def test_a():
    assert 1 == 1

def test_b():
    # body changed
    assert 2 == 3

def test_c():
    assert 3 == 3
"#;
        let diff = diff_cases(&detect_cases(before), &detect_cases(after));
        assert_eq!(diff.added.len(), 1);
        assert_eq!(diff.added[0].case_name, "test_c");
        assert_eq!(diff.modified.len(), 1);
        assert_eq!(diff.modified[0].case_name, "test_b");
        assert!(diff.deleted.is_empty());
    }

    #[test]
    fn diff_whitespace_only_is_not_modification() {
        let before = "def test_a():\n    assert  1 == 1\n";
        let after = "def test_a():\n    assert 1    ==    1\n";
        let diff = diff_cases(&detect_cases(before), &detect_cases(after));
        assert!(diff.added.is_empty());
        assert!(diff.modified.is_empty());
        assert!(diff.deleted.is_empty());
    }

    #[test]
    fn diff_empty_before_all_added() {
        let after = "def test_a():\n    pass\n";
        let diff = diff_cases(&[], &detect_cases(after));
        assert_eq!(diff.added.len(), 1);
    }

    #[test]
    fn diff_empty_after_all_deleted() {
        let before = "def test_a():\n    pass\n";
        let diff = diff_cases(&detect_cases(before), &[]);
        assert_eq!(diff.deleted.len(), 1);
    }

    #[test]
    fn async_test_functions_detected() {
        let src = r#"
async def test_async():
    await run()
"#;
        let cases = detect_cases(src);
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0].case_name, "test_async");
    }

    #[test]
    fn class_methods_without_test_prefix_are_ignored() {
        let src = r#"
class MyTests(unittest.TestCase):
    def setUp(self):
        pass

    def test_one(self):
        pass
"#;
        let cases = detect_cases(src);
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0].case_name, "test_one");
    }
}
