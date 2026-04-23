//! Orchestrates Python test-case detection for a single commit ingest.
//!
//! Given a freshly upserted commit, this service:
//!   1. Walks the diff for `.py` files.
//!   2. Reads the before/after blobs from the bare repo.
//!   3. Runs the deterministic regex detector from `tracevault-core`.
//!   4. Computes AI attribution per case against `commit_attributions`.
//!   5. Persists rows into `commit_test_cases`.
//!
//! The service is intentionally best-effort: any failure to open the repo or
//! read a blob is logged and the affected file is skipped. Commit ingest never
//! fails because of a detection problem.

use git2::{Oid, Repository};
use sqlx::PgPool;
use tracevault_core::test_classifier::python::{self, TestCase};
use tracevault_core::test_classifier::{ChangeType, ENGINE_VERSION};
use uuid::Uuid;

use crate::error::AppError;
use crate::repo::test_cases::{InsertTestCase, TestCaseRepo};
use crate::repo_manager::RepoManager;

pub struct TestCaseService;

impl TestCaseService {
    /// Detect + persist Python test cases for a commit. Returns the number of
    /// rows written.
    pub async fn detect_for_commit(
        pool: &PgPool,
        repo_manager: &RepoManager,
        commit_id: Uuid,
        repo_id: Uuid,
        commit_sha: &str,
        diff_data: &serde_json::Value,
    ) -> Result<usize, AppError> {
        let paths = python_paths_in_diff(diff_data);
        if paths.is_empty() {
            // Still clear any stale rows so re-ingest is idempotent when a .py
            // file was removed from the diff on re-push.
            TestCaseRepo::clear(pool, commit_id).await?;
            return Ok(0);
        }

        let git_repo = match repo_manager.open_repo(repo_id) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(
                    "test_cases: unable to open repo {repo_id} for commit {commit_sha}: {e}"
                );
                return Ok(0);
            }
        };

        let (after_tree_oid, before_tree_oid) = match resolve_tree_oids(&git_repo, commit_sha) {
            Ok(pair) => pair,
            Err(e) => {
                tracing::warn!("test_cases: resolve_tree_oids for {commit_sha} failed: {e}");
                return Ok(0);
            }
        };

        TestCaseRepo::clear(pool, commit_id).await?;

        let mut written = 0usize;

        for path in paths {
            let source_after = read_blob(&git_repo, after_tree_oid, &path);
            let source_before = before_tree_oid
                .map(|oid| read_blob(&git_repo, oid, &path))
                .unwrap_or_default();

            let cases_before = python::detect_cases(&source_before);
            let cases_after = python::detect_cases(&source_after);
            let diff = python::diff_cases(&cases_before, &cases_after);

            for case in &diff.added {
                Self::persist(pool, commit_id, &path, case, ChangeType::Added).await?;
                written += 1;
            }
            for case in &diff.modified {
                Self::persist(pool, commit_id, &path, case, ChangeType::Modified).await?;
                written += 1;
            }
            for case in &diff.deleted {
                Self::persist(pool, commit_id, &path, case, ChangeType::Deleted).await?;
                written += 1;
            }
        }

        Ok(written)
    }

    async fn persist(
        pool: &PgPool,
        commit_id: Uuid,
        file_path: &str,
        case: &TestCase,
        change: ChangeType,
    ) -> Result<(), AppError> {
        let ai_attributed = TestCaseRepo::ai_attributed_for_range(
            pool,
            commit_id,
            file_path,
            case.start_line as i32,
            case.end_line as i32,
        )
        .await?;

        TestCaseRepo::insert(
            pool,
            &InsertTestCase {
                commit_id,
                file_path: file_path.to_string(),
                suite_name: case.suite_name.clone(),
                case_name: case.case_name.clone(),
                start_line: case.start_line as i32,
                end_line: case.end_line as i32,
                body_hash: case.body_hash.clone(),
                change_type: change.as_char(),
                engine_version: ENGINE_VERSION.to_string(),
                ai_attributed,
            },
        )
        .await
    }
}

/// Collect unique `.py` file paths from the diff payload.
fn python_paths_in_diff(diff_data: &serde_json::Value) -> Vec<String> {
    let Some(files) = diff_data.get("files").and_then(|f| f.as_array()) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for file in files {
        let Some(path) = file.get("path").and_then(|p| p.as_str()) else {
            continue;
        };
        if !path.ends_with(".py") {
            continue;
        }
        if !out.iter().any(|p| p == path) {
            out.push(path.to_string());
        }
    }
    out
}

/// Resolve `(after_tree, Option<before_tree>)` for a commit sha. Returns
/// `None` for the before tree when the commit is a root commit.
fn resolve_tree_oids(repo: &Repository, commit_sha: &str) -> Result<(Oid, Option<Oid>), String> {
    let oid = Oid::from_str(commit_sha).map_err(|e| format!("parse sha: {e}"))?;
    let commit = repo
        .find_commit(oid)
        .map_err(|e| format!("find commit: {e}"))?;
    let after = commit.tree_id();
    let before = commit
        .parents()
        .next()
        .map(|parent| parent.tree_id());
    Ok((after, before))
}

/// Read a blob at `path` under `tree`. Returns empty string if the entry is
/// absent (file was added / deleted / renamed). Non-UTF8 blobs are lossy-decoded.
fn read_blob(repo: &Repository, tree_oid: Oid, path: &str) -> String {
    let tree = match repo.find_tree(tree_oid) {
        Ok(t) => t,
        Err(_) => return String::new(),
    };
    let entry = match tree.get_path(std::path::Path::new(path)) {
        Ok(e) => e,
        Err(_) => return String::new(),
    };
    let obj = match entry.to_object(repo) {
        Ok(o) => o,
        Err(_) => return String::new(),
    };
    let blob = match obj.as_blob() {
        Some(b) => b,
        None => return String::new(),
    };
    String::from_utf8_lossy(blob.content()).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_paths_filters_non_py() {
        let diff = serde_json::json!({
            "files": [
                {"path": "src/main.rs"},
                {"path": "tests/test_a.py"},
                {"path": "tests/test_a.py"}, // duplicate, dedup expected
                {"path": "README.md"}
            ]
        });
        let paths = python_paths_in_diff(&diff);
        assert_eq!(paths, vec!["tests/test_a.py".to_string()]);
    }
}
