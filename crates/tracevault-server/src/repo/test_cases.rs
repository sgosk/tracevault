//! DB layer for `commit_test_cases`.
//!
//! Rows are produced by the deterministic detector in
//! `tracevault_core::test_classifier::python`. `ai_attributed` is derived at
//! insert time from existing `commit_attributions` so the API and sealing
//! layers can read test cases without further joins.

use sqlx::PgPool;
use uuid::Uuid;

use crate::error::AppError;

pub struct TestCaseRow {
    pub file_path: String,
    pub suite_name: Option<String>,
    pub case_name: String,
    pub start_line: i32,
    pub end_line: i32,
    pub body_hash: String,
    pub change_type: String,
    pub ai_attributed: bool,
    pub test_class: Option<String>,
    pub classification_reasoning: Option<String>,
    pub classification_model: Option<String>,
    pub classification_prompt_version: Option<String>,
    pub classification_status: Option<String>,
}

pub struct InsertTestCase {
    pub commit_id: Uuid,
    pub file_path: String,
    pub suite_name: Option<String>,
    pub case_name: String,
    pub start_line: i32,
    pub end_line: i32,
    pub body_hash: String,
    pub change_type: char,
    pub engine_version: String,
    pub ai_attributed: bool,
}

pub struct TestCaseRepo;

impl TestCaseRepo {
    /// DELETE FROM commit_test_cases WHERE commit_id = $1. Used before re-persist
    /// so re-ingesting the same commit is idempotent.
    pub async fn clear(pool: &PgPool, commit_id: Uuid) -> Result<(), AppError> {
        sqlx::query("DELETE FROM commit_test_cases WHERE commit_id = $1")
            .bind(commit_id)
            .execute(pool)
            .await?;
        Ok(())
    }

    /// Insert a single row. `change_type` is stored as a single-char TEXT.
    pub async fn insert(pool: &PgPool, row: &InsertTestCase) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO commit_test_cases
                (commit_id, file_path, suite_name, case_name,
                 start_line, end_line, body_hash, change_type,
                 engine_version, ai_attributed)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             ON CONFLICT (commit_id, file_path, suite_name, case_name)
             DO UPDATE SET
                 start_line = EXCLUDED.start_line,
                 end_line = EXCLUDED.end_line,
                 body_hash = EXCLUDED.body_hash,
                 change_type = EXCLUDED.change_type,
                 engine_version = EXCLUDED.engine_version,
                 ai_attributed = EXCLUDED.ai_attributed",
        )
        .bind(row.commit_id)
        .bind(&row.file_path)
        .bind(&row.suite_name)
        .bind(&row.case_name)
        .bind(row.start_line)
        .bind(row.end_line)
        .bind(&row.body_hash)
        .bind(row.change_type.to_string())
        .bind(&row.engine_version)
        .bind(row.ai_attributed)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Fetch all rows for a commit in a deterministic order.
    pub async fn list_for_commit(
        pool: &PgPool,
        commit_id: Uuid,
    ) -> Result<Vec<TestCaseRow>, AppError> {
        #[allow(clippy::type_complexity)]
        let rows = sqlx::query_as::<
            _,
            (
                String,
                Option<String>,
                String,
                i32,
                i32,
                String,
                String,
                bool,
                Option<String>,
                Option<String>,
                Option<String>,
                Option<String>,
                Option<String>,
            ),
        >(
            "SELECT file_path, suite_name, case_name, start_line, end_line,
                    body_hash, change_type, ai_attributed,
                    test_class, classification_reasoning, classification_model,
                    classification_prompt_version, classification_status
             FROM commit_test_cases
             WHERE commit_id = $1
             ORDER BY file_path ASC,
                      suite_name ASC NULLS FIRST,
                      case_name ASC,
                      start_line ASC",
        )
        .bind(commit_id)
        .fetch_all(pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(
                |(
                    file_path,
                    suite_name,
                    case_name,
                    start_line,
                    end_line,
                    body_hash,
                    change_type,
                    ai_attributed,
                    test_class,
                    classification_reasoning,
                    classification_model,
                    classification_prompt_version,
                    classification_status,
                )| TestCaseRow {
                    file_path,
                    suite_name,
                    case_name,
                    start_line,
                    end_line,
                    body_hash,
                    change_type,
                    ai_attributed,
                    test_class,
                    classification_reasoning,
                    classification_model,
                    classification_prompt_version,
                    classification_status,
                },
            )
            .collect())
    }

    /// True iff there exists an attribution row whose recorded line range
    /// overlaps the given test's range with confidence above the AI threshold.
    ///
    /// File-level attributions (NULL line range) are **not** considered here
    /// even though the commit-level summary in `AttributionService::compute_summary`
    /// treats them as covering the whole file: per-test attribution must be
    /// pinned to a concrete line range, otherwise a single file-level AI event
    /// would blanket-attribute every test in the file to AI. Implements §6 of
    /// the spec.
    pub async fn ai_attributed_for_range(
        pool: &PgPool,
        commit_id: Uuid,
        file_path: &str,
        start_line: i32,
        end_line: i32,
    ) -> Result<bool, AppError> {
        let hit: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                 SELECT 1
                 FROM commit_attributions ca
                 WHERE ca.commit_id = $1
                   AND ca.file_path = $2
                   AND ca.confidence > 0.5
                   AND ca.line_start IS NOT NULL
                   AND ca.line_end IS NOT NULL
                   AND ca.line_end >= $3
                   AND ca.line_start <= $4
             )",
        )
        .bind(commit_id)
        .bind(file_path)
        .bind(start_line)
        .bind(end_line)
        .fetch_one(pool)
        .await?;
        Ok(hit)
    }

    /// Load rows pre-shaped for the canonical JSON / sealing path. Cases are
    /// bundled by file and files are sorted by path; within a file cases are
    /// sorted by `(suite_name NULLS FIRST, case_name, start_line)`.
    pub async fn canonical_files(
        pool: &PgPool,
        commit_id: Uuid,
    ) -> Result<Vec<CanonicalFile>, AppError> {
        let rows = Self::list_for_commit(pool, commit_id).await?;
        let mut files: Vec<CanonicalFile> = Vec::new();
        for row in rows {
            if files.last().map(|f| f.path.as_str()) != Some(row.file_path.as_str()) {
                files.push(CanonicalFile {
                    path: row.file_path.clone(),
                    cases: Vec::new(),
                });
            }
            if let Some(last) = files.last_mut() {
                last.cases.push(CanonicalCase {
                    suite: row.suite_name,
                    name: row.case_name,
                    change_type: row.change_type,
                    body_hash: row.body_hash,
                    start_line: row.start_line,
                    end_line: row.end_line,
                    ai_attributed: row.ai_attributed,
                });
            }
        }
        Ok(files)
    }
}

pub struct CanonicalFile {
    pub path: String,
    pub cases: Vec<CanonicalCase>,
}

pub struct CanonicalCase {
    pub suite: Option<String>,
    pub name: String,
    pub change_type: String,
    pub body_hash: String,
    pub start_line: i32,
    pub end_line: i32,
    pub ai_attributed: bool,
}
