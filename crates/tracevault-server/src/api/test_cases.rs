//! HTTP handlers for the per-commit and per-repo test-case views.
//!
//! These endpoints serve the "Test changes" section on the commit detail page
//! and the "Test contributions" widget on the analytics page.

use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::AppError;
use crate::extractors::OrgAuth;
use crate::AppState;

// ── Commit: GET /api/v1/orgs/{slug}/traces/commits/{id}/test-cases ──

#[derive(Debug, Serialize)]
pub struct CommitTestCaseSummaryByType {
    pub added: i64,
    pub modified: i64,
    pub deleted: i64,
}

#[derive(Debug, Serialize)]
pub struct CommitTestCaseSummary {
    pub added: i64,
    pub modified: i64,
    pub deleted: i64,
    pub ai_attributed: CommitTestCaseSummaryByType,
}

#[derive(Debug, Serialize)]
pub struct CommitTestCase {
    pub file_path: String,
    pub suite: Option<String>,
    pub name: String,
    pub change_type: String,
    pub start_line: i32,
    pub end_line: i32,
    pub ai_attributed: bool,
    pub class: Option<String>,
    pub reasoning: Option<String>,
    pub status: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ClassifierInfo {
    pub model: String,
    pub prompt_version: String,
}

#[derive(Debug, Serialize)]
pub struct CommitTestCaseResponse {
    pub summary: CommitTestCaseSummary,
    pub cases: Vec<CommitTestCase>,
    pub engine_version: &'static str,
    pub classifier: Option<ClassifierInfo>,
    pub classification_pending: bool,
}

pub async fn get_commit_test_cases(
    State(state): State<AppState>,
    auth: OrgAuth,
    Path((_slug, commit_id)): Path<(String, Uuid)>,
) -> Result<Json<CommitTestCaseResponse>, AppError> {
    // Ensure commit belongs to the caller's org.
    let exists: Option<Uuid> = sqlx::query_scalar(
        "SELECT c.id
         FROM commits c
         JOIN repos r ON c.repo_id = r.id
         WHERE c.id = $1 AND r.org_id = $2",
    )
    .bind(commit_id)
    .bind(auth.org_id)
    .fetch_optional(&state.pool)
    .await?;

    if exists.is_none() {
        return Err(AppError::NotFound("Commit not found".into()));
    }

    let rows =
        crate::repo::test_cases::TestCaseRepo::list_for_commit(&state.pool, commit_id).await?;

    let mut summary = CommitTestCaseSummary {
        added: 0,
        modified: 0,
        deleted: 0,
        ai_attributed: CommitTestCaseSummaryByType {
            added: 0,
            modified: 0,
            deleted: 0,
        },
    };

    let mut cases: Vec<CommitTestCase> = Vec::with_capacity(rows.len());
    let mut classifier: Option<ClassifierInfo> = None;
    let mut classification_pending = false;
    for row in rows {
        let ct = row.change_type.as_str();
        match ct {
            "A" => {
                summary.added += 1;
                if row.ai_attributed {
                    summary.ai_attributed.added += 1;
                }
            }
            "M" => {
                summary.modified += 1;
                if row.ai_attributed {
                    summary.ai_attributed.modified += 1;
                }
            }
            "D" => {
                summary.deleted += 1;
                if row.ai_attributed {
                    summary.ai_attributed.deleted += 1;
                }
            }
            _ => {}
        }

        if classifier.is_none() {
            if let (Some(m), Some(v)) = (
                row.classification_model.as_ref(),
                row.classification_prompt_version.as_ref(),
            ) {
                classifier = Some(ClassifierInfo {
                    model: m.clone(),
                    prompt_version: v.clone(),
                });
            }
        }
        if matches!(row.classification_status.as_deref(), Some("pending") | None)
            && matches!(ct, "A" | "M")
        {
            classification_pending = true;
        }

        cases.push(CommitTestCase {
            file_path: row.file_path,
            suite: row.suite_name,
            name: row.case_name,
            change_type: row.change_type,
            start_line: row.start_line,
            end_line: row.end_line,
            ai_attributed: row.ai_attributed,
            class: row.test_class,
            reasoning: row.classification_reasoning,
            status: row.classification_status,
        });
    }

    // A → M → D ordering with file path tiebreak, to match the UI spec.
    cases.sort_by(|a, b| {
        change_rank(&a.change_type)
            .cmp(&change_rank(&b.change_type))
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| a.suite.cmp(&b.suite))
            .then_with(|| a.name.cmp(&b.name))
    });

    Ok(Json(CommitTestCaseResponse {
        summary,
        cases,
        engine_version: tracevault_core::test_classifier::ENGINE_VERSION,
        classifier,
        classification_pending,
    }))
}

fn change_rank(c: &str) -> u8 {
    match c {
        "A" => 0,
        "M" => 1,
        "D" => 2,
        _ => 3,
    }
}

fn entry_total(ai: &TestCaseByType, human: &TestCaseByType) -> i64 {
    ai.added + ai.modified + ai.deleted + human.added + human.modified + human.deleted
}

// ── Analytics: GET /api/v1/orgs/{slug}/analytics/test-cases ──────────

#[derive(Debug, Deserialize)]
pub struct AnalyticsTestCasesQuery {
    pub repo: Option<String>,
    pub from: Option<chrono::DateTime<chrono::Utc>>,
    pub to: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Debug, Serialize, Default, Clone)]
pub struct TestCaseTotals {
    pub added: i64,
    pub modified: i64,
    pub deleted: i64,
}

#[derive(Debug, Serialize, Clone)]
pub struct TestCaseWeekBucket {
    pub week_start: String,
    pub added: i64,
    pub modified: i64,
    pub deleted: i64,
    pub ai_added: i64,
    pub ai_modified: i64,
    pub ai_deleted: i64,
}

#[derive(Debug, Serialize, Default, Clone)]
pub struct TestCaseByType {
    pub added: i64,
    pub modified: i64,
    pub deleted: i64,
}

#[derive(Debug, Serialize, Clone)]
pub struct TestCaseByRepoEntry {
    pub repo: String,
    pub ai: TestCaseByType,
    pub human: TestCaseByType,
}

#[derive(Debug, Serialize, Clone)]
pub struct TestCaseByAuthorEntry {
    pub author: String,
    pub ai: TestCaseByType,
    pub human: TestCaseByType,
}

#[derive(Debug, Serialize, Clone)]
pub struct TestCaseTopFileEntry {
    pub file_path: String,
    pub ai: i64,
    pub human: i64,
    pub total: i64,
}

#[derive(Debug, Serialize)]
pub struct TestCaseAnalyticsResponse {
    pub totals: TestCaseTotals,
    pub ai_totals: TestCaseTotals,
    pub time_series: Vec<TestCaseWeekBucket>,
    pub by_repo: Vec<TestCaseByRepoEntry>,
    pub by_author: Vec<TestCaseByAuthorEntry>,
    pub top_files: Vec<TestCaseTopFileEntry>,
}

pub async fn get_analytics_test_cases(
    State(state): State<AppState>,
    auth: OrgAuth,
    Query(q): Query<AnalyticsTestCasesQuery>,
) -> Result<Json<TestCaseAnalyticsResponse>, AppError> {
    // Aggregate totals by change_type and ai_attributed.
    let rows = sqlx::query_as::<_, (String, bool, i64)>(
        "SELECT ctc.change_type, ctc.ai_attributed, COUNT(*)
         FROM commit_test_cases ctc
         JOIN commits c ON c.id = ctc.commit_id
         JOIN repos r ON r.id = c.repo_id
         WHERE r.org_id = $1
           AND ($2::TEXT IS NULL OR r.name = $2)
           AND ($3::TIMESTAMPTZ IS NULL OR c.committed_at >= $3)
           AND ($4::TIMESTAMPTZ IS NULL OR c.committed_at <= $4)
         GROUP BY ctc.change_type, ctc.ai_attributed",
    )
    .bind(auth.org_id)
    .bind(&q.repo)
    .bind(q.from)
    .bind(q.to)
    .fetch_all(&state.pool)
    .await?;

    let mut totals = TestCaseTotals::default();
    let mut ai_totals = TestCaseTotals::default();
    for (change_type, ai, count) in rows {
        match change_type.as_str() {
            "A" => {
                totals.added += count;
                if ai {
                    ai_totals.added += count;
                }
            }
            "M" => {
                totals.modified += count;
                if ai {
                    ai_totals.modified += count;
                }
            }
            "D" => {
                totals.deleted += count;
                if ai {
                    ai_totals.deleted += count;
                }
            }
            _ => {}
        }
    }

    // Weekly time series. `date_trunc('week', ...)` aligns to ISO-week Monday.
    let weekly = sqlx::query_as::<_, (chrono::DateTime<chrono::Utc>, String, bool, i64)>(
        "SELECT date_trunc('week', c.committed_at) AS week_start,
                ctc.change_type,
                ctc.ai_attributed,
                COUNT(*) AS cnt
         FROM commit_test_cases ctc
         JOIN commits c ON c.id = ctc.commit_id
         JOIN repos r ON r.id = c.repo_id
         WHERE r.org_id = $1
           AND c.committed_at IS NOT NULL
           AND ($2::TEXT IS NULL OR r.name = $2)
           AND ($3::TIMESTAMPTZ IS NULL OR c.committed_at >= $3)
           AND ($4::TIMESTAMPTZ IS NULL OR c.committed_at <= $4)
         GROUP BY week_start, ctc.change_type, ctc.ai_attributed
         ORDER BY week_start ASC",
    )
    .bind(auth.org_id)
    .bind(&q.repo)
    .bind(q.from)
    .bind(q.to)
    .fetch_all(&state.pool)
    .await?;

    let mut series: Vec<TestCaseWeekBucket> = Vec::new();
    for (week_start, change_type, ai, count) in weekly {
        let key = week_start.format("%Y-%m-%d").to_string();
        let bucket = match series.iter_mut().find(|b| b.week_start == key) {
            Some(b) => b,
            None => {
                series.push(TestCaseWeekBucket {
                    week_start: key.clone(),
                    added: 0,
                    modified: 0,
                    deleted: 0,
                    ai_added: 0,
                    ai_modified: 0,
                    ai_deleted: 0,
                });
                series.last_mut().unwrap()
            }
        };
        match change_type.as_str() {
            "A" => {
                bucket.added += count;
                if ai {
                    bucket.ai_added += count;
                }
            }
            "M" => {
                bucket.modified += count;
                if ai {
                    bucket.ai_modified += count;
                }
            }
            "D" => {
                bucket.deleted += count;
                if ai {
                    bucket.ai_deleted += count;
                }
            }
            _ => {}
        }
    }

    // --- by_repo ---
    let by_repo_rows = sqlx::query_as::<_, (String, String, bool, i64)>(
        "SELECT r.name, ctc.change_type, ctc.ai_attributed, COUNT(*)
         FROM commit_test_cases ctc
         JOIN commits c ON c.id = ctc.commit_id
         JOIN repos r ON r.id = c.repo_id
         WHERE r.org_id = $1
           AND ($2::TEXT IS NULL OR r.name = $2)
           AND ($3::TIMESTAMPTZ IS NULL OR c.committed_at >= $3)
           AND ($4::TIMESTAMPTZ IS NULL OR c.committed_at <= $4)
         GROUP BY r.name, ctc.change_type, ctc.ai_attributed",
    )
    .bind(auth.org_id)
    .bind(&q.repo)
    .bind(q.from)
    .bind(q.to)
    .fetch_all(&state.pool)
    .await?;

    let mut by_repo: Vec<TestCaseByRepoEntry> = Vec::new();
    for (repo_name, change_type, ai, count) in by_repo_rows {
        let entry = match by_repo.iter_mut().find(|e| e.repo == repo_name) {
            Some(e) => e,
            None => {
                by_repo.push(TestCaseByRepoEntry {
                    repo: repo_name.clone(),
                    ai: TestCaseByType::default(),
                    human: TestCaseByType::default(),
                });
                by_repo.last_mut().unwrap()
            }
        };
        let bucket = if ai { &mut entry.ai } else { &mut entry.human };
        match change_type.as_str() {
            "A" => bucket.added += count,
            "M" => bucket.modified += count,
            "D" => bucket.deleted += count,
            _ => {}
        }
    }
    by_repo.sort_by(|a, b| entry_total(&b.ai, &b.human).cmp(&entry_total(&a.ai, &a.human)));
    by_repo.truncate(10);

    // --- by_author ---
    let by_author_rows = sqlx::query_as::<_, (String, String, bool, i64)>(
        "SELECT COALESCE(c.author, 'unknown') AS author,
                ctc.change_type,
                ctc.ai_attributed,
                COUNT(*)
         FROM commit_test_cases ctc
         JOIN commits c ON c.id = ctc.commit_id
         JOIN repos r ON r.id = c.repo_id
         WHERE r.org_id = $1
           AND ($2::TEXT IS NULL OR r.name = $2)
           AND ($3::TIMESTAMPTZ IS NULL OR c.committed_at >= $3)
           AND ($4::TIMESTAMPTZ IS NULL OR c.committed_at <= $4)
         GROUP BY author, ctc.change_type, ctc.ai_attributed",
    )
    .bind(auth.org_id)
    .bind(&q.repo)
    .bind(q.from)
    .bind(q.to)
    .fetch_all(&state.pool)
    .await?;

    let mut by_author: Vec<TestCaseByAuthorEntry> = Vec::new();
    for (author_name, change_type, ai, count) in by_author_rows {
        let entry = match by_author.iter_mut().find(|e| e.author == author_name) {
            Some(e) => e,
            None => {
                by_author.push(TestCaseByAuthorEntry {
                    author: author_name.clone(),
                    ai: TestCaseByType::default(),
                    human: TestCaseByType::default(),
                });
                by_author.last_mut().unwrap()
            }
        };
        let bucket = if ai { &mut entry.ai } else { &mut entry.human };
        match change_type.as_str() {
            "A" => bucket.added += count,
            "M" => bucket.modified += count,
            "D" => bucket.deleted += count,
            _ => {}
        }
    }
    by_author.sort_by(|a, b| entry_total(&b.ai, &b.human).cmp(&entry_total(&a.ai, &a.human)));
    by_author.truncate(10);

    // --- top_files ---
    let top_files_rows = sqlx::query_as::<_, (String, bool, i64)>(
        "SELECT ctc.file_path, ctc.ai_attributed, COUNT(*)
         FROM commit_test_cases ctc
         JOIN commits c ON c.id = ctc.commit_id
         JOIN repos r ON r.id = c.repo_id
         WHERE r.org_id = $1
           AND ($2::TEXT IS NULL OR r.name = $2)
           AND ($3::TIMESTAMPTZ IS NULL OR c.committed_at >= $3)
           AND ($4::TIMESTAMPTZ IS NULL OR c.committed_at <= $4)
         GROUP BY ctc.file_path, ctc.ai_attributed",
    )
    .bind(auth.org_id)
    .bind(&q.repo)
    .bind(q.from)
    .bind(q.to)
    .fetch_all(&state.pool)
    .await?;

    let mut top_files: Vec<TestCaseTopFileEntry> = Vec::new();
    for (file_path, ai, count) in top_files_rows {
        let entry = match top_files.iter_mut().find(|e| e.file_path == file_path) {
            Some(e) => e,
            None => {
                top_files.push(TestCaseTopFileEntry {
                    file_path: file_path.clone(),
                    ai: 0,
                    human: 0,
                    total: 0,
                });
                top_files.last_mut().unwrap()
            }
        };
        if ai {
            entry.ai += count;
        } else {
            entry.human += count;
        }
        entry.total += count;
    }
    top_files.sort_by(|a, b| b.total.cmp(&a.total));
    top_files.truncate(10);

    Ok(Json(TestCaseAnalyticsResponse {
        totals,
        ai_totals,
        time_series: series,
        by_repo,
        by_author,
        top_files,
    }))
}

// ── Repo: GET /api/v1/orgs/{slug}/repos/{id}/test-cases ──────────────

#[derive(Debug, Serialize)]
pub struct RepoTestCase {
    pub file_path: String,
    pub suite: Option<String>,
    pub name: String,
    pub class: Option<String>,
    pub added_by: Option<String>,
    pub added_at: Option<chrono::DateTime<chrono::Utc>>,
    pub last_change_type: String,
    pub last_committed_at: Option<chrono::DateTime<chrono::Utc>>,
    pub start_line: Option<i32>,
    pub end_line: Option<i32>,
    pub last_commit_sha: Option<String>,
    pub ai_events: i64,
    pub human_events: i64,
    pub ai_percent: i32,
}

#[derive(Debug, Serialize)]
pub struct RepoTestCasesResponse {
    pub cases: Vec<RepoTestCase>,
    pub classification_pending: i64,
}

pub async fn get_repo_test_cases(
    State(state): State<AppState>,
    auth: OrgAuth,
    Path((_slug, repo_id)): Path<(String, Uuid)>,
) -> Result<Json<RepoTestCasesResponse>, AppError> {
    // Scope check: the repo must belong to the caller's org.
    let exists: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM repos WHERE id = $1 AND org_id = $2")
            .bind(repo_id)
            .bind(auth.org_id)
            .fetch_optional(&state.pool)
            .await?;

    if exists.is_none() {
        return Err(AppError::NotFound("Repo not found".into()));
    }

    #[allow(clippy::type_complexity)]
    let rows = sqlx::query_as::<
        _,
        (
            String,
            Option<String>,
            String,
            Option<String>,
            Option<chrono::DateTime<chrono::Utc>>,
            Option<chrono::DateTime<chrono::Utc>>,
            Option<String>,
            String,
            Option<i32>,
            Option<i32>,
            Option<String>,
            i64,
            i64,
        ),
    >(
        r#"
        SELECT
            ctc.file_path,
            ctc.suite_name,
            ctc.case_name,
            (ARRAY_AGG(c.author ORDER BY c.committed_at ASC NULLS LAST)
                 FILTER (WHERE ctc.change_type = 'A'))[1]                    AS added_by,
            MIN(c.committed_at) FILTER (WHERE ctc.change_type = 'A')         AS added_at,
            MAX(c.committed_at)                                              AS last_committed_at,
            (ARRAY_AGG(ctc.test_class ORDER BY c.committed_at DESC NULLS LAST)
                 FILTER (WHERE ctc.test_class IS NOT NULL))[1]               AS test_class,
            (ARRAY_AGG(ctc.change_type ORDER BY c.committed_at DESC NULLS LAST))[1]
                                                                             AS last_change_type,
            (ARRAY_AGG(ctc.start_line ORDER BY c.committed_at DESC NULLS LAST)
                 FILTER (WHERE ctc.change_type IN ('A','M')))[1]             AS start_line,
            (ARRAY_AGG(ctc.end_line ORDER BY c.committed_at DESC NULLS LAST)
                 FILTER (WHERE ctc.change_type IN ('A','M')))[1]             AS end_line,
            (ARRAY_AGG(c.commit_sha ORDER BY c.committed_at DESC NULLS LAST)
                 FILTER (WHERE ctc.change_type IN ('A','M')))[1]             AS last_commit_sha,
            COUNT(*) FILTER (WHERE ctc.ai_attributed AND ctc.change_type IN ('A','M'))       AS ai_events,
            COUNT(*) FILTER (WHERE NOT ctc.ai_attributed AND ctc.change_type IN ('A','M'))   AS human_events
        FROM commit_test_cases ctc
        JOIN commits c ON c.id = ctc.commit_id
        WHERE c.repo_id = $1
        GROUP BY ctc.file_path, ctc.suite_name, ctc.case_name
        ORDER BY ctc.file_path ASC, ctc.suite_name ASC NULLS FIRST, ctc.case_name ASC
        "#,
    )
    .bind(repo_id)
    .fetch_all(&state.pool)
    .await?;

    let mut cases: Vec<RepoTestCase> = Vec::with_capacity(rows.len());
    for (
        file_path,
        suite,
        name,
        added_by,
        added_at,
        last_committed_at,
        test_class,
        last_change_type,
        start_line,
        end_line,
        last_commit_sha,
        ai_events,
        human_events,
    ) in rows
    {
        let total = ai_events + human_events;
        let ai_percent = if total > 0 {
            ((ai_events as f64 / total as f64) * 100.0).round() as i32
        } else {
            0
        };
        cases.push(RepoTestCase {
            file_path,
            suite,
            name,
            class: test_class,
            added_by,
            added_at,
            last_change_type,
            last_committed_at,
            start_line,
            end_line,
            last_commit_sha,
            ai_events,
            human_events,
            ai_percent,
        });
    }

    let classification_pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM commit_test_cases ctc
         JOIN commits c ON c.id = ctc.commit_id
         WHERE c.repo_id = $1
           AND ctc.change_type IN ('A','M')
           AND (ctc.classification_status IS NULL OR ctc.classification_status = 'pending')",
    )
    .bind(repo_id)
    .fetch_one(&state.pool)
    .await?;

    Ok(Json(RepoTestCasesResponse {
        cases,
        classification_pending,
    }))
}

// ── Admin: POST /api/v1/orgs/{slug}/admin/classify-backlog ───────────

#[derive(Debug, Serialize)]
pub struct BacklogResponse {
    pub commits_queued: usize,
    pub classifier_enabled: bool,
}

/// Kicks off LLM classification for every still-pending test case in the
/// caller's org. Runs in the background via `tokio::spawn`; the response is
/// returned immediately with the number of commits that were queued.
pub async fn post_classify_backlog(
    State(state): State<AppState>,
    auth: OrgAuth,
    Path(_slug): Path<String>,
) -> Result<Json<BacklogResponse>, AppError> {
    let Some(llm) = state.classifier_llm.clone() else {
        return Ok(Json(BacklogResponse {
            commits_queued: 0,
            classifier_enabled: false,
        }));
    };

    // Count how many distinct commits still need classification.
    let pending_commits: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT c.id)
         FROM commits c
         JOIN repos r ON r.id = c.repo_id
         JOIN commit_test_cases ctc ON ctc.commit_id = c.id
         WHERE r.org_id = $1
           AND ctc.classification_status = 'pending'
           AND ctc.change_type IN ('A','M')",
    )
    .bind(auth.org_id)
    .fetch_one(&state.pool)
    .await?;

    let pool = state.pool.clone();
    let repo_manager = state.repo_manager.clone();
    let org_id = auth.org_id;
    tokio::spawn(async move {
        match crate::service::test_classifier::TestClassifier::classify_backlog_for_org(
            pool,
            repo_manager,
            llm,
            org_id,
        )
        .await
        {
            Ok(n) => tracing::info!("Classify-backlog finished for org {org_id}: {n} commits"),
            Err(e) => tracing::warn!("Classify-backlog for org {org_id} failed: {e}"),
        }
    });

    Ok(Json(BacklogResponse {
        commits_queued: pending_commits.max(0) as usize,
        classifier_enabled: true,
    }))
}
