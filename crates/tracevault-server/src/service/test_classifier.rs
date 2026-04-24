//! LLM-based test-case classifier.
//!
//! Runs in a background task spawned after `TestCaseService::detect_for_commit`
//! finishes persistence. The classifier reads rows with
//! `classification_status = 'pending'` for a commit, calls OpenAI's
//! chat/completions API (hardcoded prompt v1), and updates rows with one of
//! `unit | integration | e2e | other | unknown`.
//!
//! The dedicated `ClassifierClient` bypasses the shared `StoryLlm` trait
//! because the classifier needs `max_completion_tokens` and
//! `reasoning_effort: minimal`: gpt-5 family models ignore the legacy
//! `max_tokens` and, without `reasoning_effort=minimal`, burn the entire
//! budget on hidden chain-of-thought tokens, leaving `content` empty.
//!
//! Failures are best-effort: a row stuck on an LLM error is marked
//! `status='failed'` with `class='unknown'`. The commit seal is not touched —
//! classification is DB-only side-data.

use git2::{Oid, Repository};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::sync::Arc;
use tokio::task::JoinSet;
use uuid::Uuid;

use crate::repo_manager::RepoManager;

pub const PROMPT_VERSION: &str = "v1";
const DEFAULT_CONCURRENCY: usize = 3;
const MAX_COMPLETION_TOKENS: u32 = 400;

/// HTTP client for the OpenAI chat/completions endpoint tuned for the
/// classifier: uses `max_completion_tokens` (required by gpt-5 family) and
/// `reasoning_effort: minimal` (prevents reasoning models from consuming the
/// whole token budget on hidden CoT).
pub struct ClassifierClient {
    client: reqwest::Client,
    api_key: String,
    pub model: String,
    base_url: String,
}

impl ClassifierClient {
    pub fn new(api_key: String, model: String) -> Self {
        Self {
            client: reqwest::Client::new(),
            api_key,
            model,
            base_url: "https://api.openai.com".to_string(),
        }
    }

    #[cfg(test)]
    pub fn with_base_url(api_key: String, model: String, base_url: String) -> Self {
        Self {
            client: reqwest::Client::new(),
            api_key,
            model,
            base_url,
        }
    }

    pub async fn generate(&self, prompt: &str) -> Result<String, String> {
        let resp = self
            .client
            .post(format!("{}/v1/chat/completions", self.base_url))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("content-type", "application/json")
            .json(&serde_json::json!({
                "model": self.model,
                "max_completion_tokens": MAX_COMPLETION_TOKENS,
                "reasoning_effort": "minimal",
                "messages": [{"role": "user", "content": prompt}]
            }))
            .send()
            .await
            .map_err(|e| e.to_string())?;

        let status = resp.status();
        let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("openai {status}: {body}"));
        }
        body["choices"][0]["message"]["content"]
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| format!("unexpected response: {body}"))
    }
}

const PROMPT_TEMPLATE: &str = r#"You are classifying a Python test case. Choose exactly one class:

- unit: isolated, no DB / network / filesystem. Mocks and in-memory fakes are OK.
- integration: uses a real DB (testcontainers, real ORM against a live engine), HTTP mocks with wiremock/pact, subprocesses, message brokers, or in-process wiring of real components.
- e2e: full system flow — browser automation (Selenium/Playwright), requests to a running server process, CLI invocations.
- other: benchmark, smoke test, fixture, helper, or anything that does not fit above.

Test case:
  file_path: {file_path}
  suite: {suite}
  name: {case_name}

Imports in file:
{imports}

Source:
{source}

Respond with JSON only, no prose, no markdown fences:
{"class": "unit|integration|e2e|other", "reasoning": "<one short sentence citing specific signals from the code>"}"#;

pub struct TestClassifier;

struct PendingCase {
    file_path: String,
    suite_name: Option<String>,
    case_name: String,
    start_line: i32,
    end_line: i32,
    body_hash: String,
}

pub struct ClassOutcome {
    pub test_class: String,
    pub reasoning: Option<String>,
    pub status: &'static str,
}

impl TestClassifier {
    /// Classify all pending rows for a single commit. Best-effort; never
    /// returns `Err` to the caller — errors are logged and recorded per row.
    pub async fn classify_commit(
        pool: PgPool,
        repo_manager: RepoManager,
        llm: Arc<ClassifierClient>,
        commit_id: Uuid,
        repo_id: Uuid,
        commit_sha: String,
    ) {
        let pending = match fetch_pending(&pool, commit_id).await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("classifier: fetch pending for {commit_sha} failed: {e}");
                return;
            }
        };
        if pending.is_empty() {
            return;
        }

        let git_repo = match repo_manager.open_repo(repo_id) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("classifier: open_repo {repo_id} failed: {e}");
                return;
            }
        };

        let tree_oid = match resolve_after_tree(&git_repo, &commit_sha) {
            Ok(oid) => oid,
            Err(e) => {
                tracing::warn!("classifier: resolve_tree for {commit_sha} failed: {e}");
                return;
            }
        };

        let model = llm.model.clone();
        let mut set: JoinSet<()> = JoinSet::new();
        let mut iter = pending.into_iter();

        let spawn_one = |case: PendingCase,
                         set: &mut JoinSet<()>,
                         pool: PgPool,
                         llm: Arc<ClassifierClient>,
                         model: String,
                         source: String,
                         imports: String,
                         commit_id: Uuid| {
            set.spawn(async move {
                classify_and_persist(
                    &pool, &llm, &model, commit_id, &case, &source, &imports,
                )
                .await;
            });
        };

        // Prime the worker pool with DEFAULT_CONCURRENCY tasks.
        for _ in 0..DEFAULT_CONCURRENCY {
            let Some(case) = iter.next() else { break };
            let (source, imports) = read_source_and_imports(&git_repo, tree_oid, &case);
            spawn_one(
                case,
                &mut set,
                pool.clone(),
                llm.clone(),
                model.clone(),
                source,
                imports,
                commit_id,
            );
        }

        // As each task finishes, kick off the next pending case.
        while let Some(res) = set.join_next().await {
            if let Err(e) = res {
                tracing::warn!("classifier: task join error: {e}");
            }
            if let Some(case) = iter.next() {
                let (source, imports) = read_source_and_imports(&git_repo, tree_oid, &case);
                spawn_one(
                    case,
                    &mut set,
                    pool.clone(),
                    llm.clone(),
                    model.clone(),
                    source,
                    imports,
                    commit_id,
                );
            }
        }
    }

    /// Classify every still-pending row across all commits in an org. Used by
    /// the admin backfill endpoint. Spawns a classifier task per commit.
    pub async fn classify_backlog_for_org(
        pool: PgPool,
        repo_manager: RepoManager,
        llm: Arc<ClassifierClient>,
        org_id: Uuid,
    ) -> Result<usize, sqlx::Error> {
        let commits: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
            "SELECT DISTINCT c.id, c.repo_id, c.commit_sha
             FROM commits c
             JOIN repos r ON r.id = c.repo_id
             JOIN commit_test_cases ctc ON ctc.commit_id = c.id
             WHERE r.org_id = $1
               AND ctc.classification_status = 'pending'
               AND ctc.change_type IN ('A','M')",
        )
        .bind(org_id)
        .fetch_all(&pool)
        .await?;

        let count = commits.len();
        for (commit_id, repo_id, commit_sha) in commits {
            Self::classify_commit(
                pool.clone(),
                repo_manager.clone(),
                llm.clone(),
                commit_id,
                repo_id,
                commit_sha,
            )
            .await;
        }
        Ok(count)
    }
}

async fn fetch_pending(pool: &PgPool, commit_id: Uuid) -> Result<Vec<PendingCase>, sqlx::Error> {
    let rows: Vec<(String, Option<String>, String, i32, i32, String)> = sqlx::query_as(
        "SELECT file_path, suite_name, case_name, start_line, end_line, body_hash
         FROM commit_test_cases
         WHERE commit_id = $1
           AND classification_status = 'pending'
           AND change_type IN ('A','M')",
    )
    .bind(commit_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(
            |(file_path, suite_name, case_name, start_line, end_line, body_hash)| PendingCase {
                file_path,
                suite_name,
                case_name,
                start_line,
                end_line,
                body_hash,
            },
        )
        .collect())
}

fn resolve_after_tree(repo: &Repository, commit_sha: &str) -> Result<Oid, String> {
    let oid = Oid::from_str(commit_sha).map_err(|e| format!("parse sha: {e}"))?;
    let commit = repo.find_commit(oid).map_err(|e| format!("find: {e}"))?;
    Ok(commit.tree_id())
}

fn read_source_and_imports(repo: &Repository, tree_oid: Oid, case: &PendingCase) -> (String, String) {
    let content = read_blob(repo, tree_oid, &case.file_path);
    let source = slice_lines(&content, case.start_line as usize, case.end_line as usize);
    let imports = collect_imports(&content);
    (source, imports)
}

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

fn slice_lines(content: &str, start_line: usize, end_line: usize) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let s = start_line.saturating_sub(1);
    let e = end_line.min(lines.len());
    if s >= e {
        return String::new();
    }
    lines[s..e].join("\n")
}

fn collect_imports(content: &str) -> String {
    content
        .lines()
        .take(80)
        .filter(|l| {
            let t = l.trim_start();
            t.starts_with("import ") || t.starts_with("from ")
        })
        .take(30)
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn cache_key(model: &str, body_hash: &str) -> String {
    let mut h = Sha256::new();
    h.update(model.as_bytes());
    h.update(b"|");
    h.update(PROMPT_VERSION.as_bytes());
    h.update(b"|");
    h.update(body_hash.as_bytes());
    hex::encode(h.finalize())
}

async fn cache_get(
    pool: &PgPool,
    key: &str,
) -> Result<Option<(String, Option<String>)>, sqlx::Error> {
    let row: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT test_class, reasoning FROM test_classification_cache WHERE cache_key = $1",
    )
    .bind(key)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

async fn cache_put(
    pool: &PgPool,
    key: &str,
    class: &str,
    reasoning: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO test_classification_cache (cache_key, test_class, reasoning)
         VALUES ($1, $2, $3) ON CONFLICT (cache_key) DO NOTHING",
    )
    .bind(key)
    .bind(class)
    .bind(reasoning)
    .execute(pool)
    .await?;
    Ok(())
}

async fn classify_and_persist(
    pool: &PgPool,
    llm: &Arc<ClassifierClient>,
    model: &str,
    commit_id: Uuid,
    case: &PendingCase,
    source: &str,
    imports: &str,
) {
    let key = cache_key(model, &case.body_hash);

    // Cache lookup first.
    let outcome = match cache_get(pool, &key).await {
        Ok(Some((class, reasoning))) => ClassOutcome {
            test_class: class,
            reasoning,
            status: "classified",
        },
        Ok(None) => match run_llm(llm, case, source, imports).await {
            Ok(o) => {
                if o.status == "classified" {
                    let _ = cache_put(pool, &key, &o.test_class, o.reasoning.as_deref()).await;
                }
                o
            }
            Err(e) => {
                tracing::warn!(
                    "classifier: LLM call failed for {} :: {}: {e}",
                    case.file_path,
                    case.case_name
                );
                ClassOutcome {
                    test_class: "unknown".to_string(),
                    reasoning: None,
                    status: "failed",
                }
            }
        },
        Err(e) => {
            tracing::warn!("classifier: cache lookup failed: {e}");
            // Proceed to LLM anyway; this is just a cache miss path.
            match run_llm(llm, case, source, imports).await {
                Ok(o) => o,
                Err(e2) => {
                    tracing::warn!("classifier: LLM fallback also failed: {e2}");
                    ClassOutcome {
                        test_class: "unknown".to_string(),
                        reasoning: None,
                        status: "failed",
                    }
                }
            }
        }
    };

    if let Err(e) = update_row(pool, commit_id, case, model, &outcome).await {
        tracing::warn!(
            "classifier: row update failed for {} :: {}: {e}",
            case.file_path,
            case.case_name
        );
    }
}

async fn run_llm(
    llm: &Arc<ClassifierClient>,
    case: &PendingCase,
    source: &str,
    imports: &str,
) -> Result<ClassOutcome, String> {
    let prompt = PROMPT_TEMPLATE
        .replace("{file_path}", &case.file_path)
        .replace(
            "{suite}",
            case.suite_name.as_deref().unwrap_or("<module-level>"),
        )
        .replace("{case_name}", &case.case_name)
        .replace(
            "{imports}",
            if imports.is_empty() {
                "(none)"
            } else {
                imports
            },
        )
        .replace("{source}", source);

    let timeout = std::time::Duration::from_secs(15);
    let raw = tokio::time::timeout(timeout, llm.generate(&prompt))
        .await
        .map_err(|_| "timeout".to_string())??;

    parse_response(&raw)
}

fn parse_response(raw: &str) -> Result<ClassOutcome, String> {
    // LLMs sometimes wrap JSON in ```json fences despite instructions; strip.
    let cleaned = raw.trim();
    let cleaned = cleaned
        .strip_prefix("```json")
        .or_else(|| cleaned.strip_prefix("```"))
        .unwrap_or(cleaned)
        .trim_end_matches("```")
        .trim();

    let v: serde_json::Value = serde_json::from_str(cleaned)
        .map_err(|e| format!("json parse: {e}: body={cleaned}"))?;

    let class = v
        .get("class")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "no class field".to_string())?
        .to_lowercase();

    let normalised = match class.as_str() {
        "unit" | "integration" | "e2e" | "other" => class,
        _ => return Err(format!("unknown class: {class}")),
    };

    let reasoning = v
        .get("reasoning")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string());

    Ok(ClassOutcome {
        test_class: normalised,
        reasoning,
        status: "classified",
    })
}

async fn update_row(
    pool: &PgPool,
    commit_id: Uuid,
    case: &PendingCase,
    model: &str,
    outcome: &ClassOutcome,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE commit_test_cases
         SET test_class = $1,
             classification_reasoning = $2,
             classification_model = $3,
             classification_prompt_version = $4,
             classification_status = $5
         WHERE commit_id = $6
           AND file_path = $7
           AND (suite_name IS NOT DISTINCT FROM $8)
           AND case_name = $9",
    )
    .bind(&outcome.test_class)
    .bind(outcome.reasoning.as_deref())
    .bind(model)
    .bind(PROMPT_VERSION)
    .bind(outcome.status)
    .bind(commit_id)
    .bind(&case.file_path)
    .bind(&case.suite_name)
    .bind(&case.case_name)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bare_json() {
        let o = parse_response(r#"{"class": "unit", "reasoning": "no deps"}"#).unwrap();
        assert_eq!(o.test_class, "unit");
        assert_eq!(o.reasoning.as_deref(), Some("no deps"));
        assert_eq!(o.status, "classified");
    }

    #[test]
    fn parse_strips_markdown_fence() {
        let o = parse_response("```json\n{\"class\":\"integration\",\"reasoning\":\"db\"}\n```")
            .unwrap();
        assert_eq!(o.test_class, "integration");
    }

    #[test]
    fn parse_normalises_case() {
        let o = parse_response(r#"{"class": "UNIT", "reasoning": "x"}"#).unwrap();
        assert_eq!(o.test_class, "unit");
    }

    #[test]
    fn parse_rejects_unknown_class() {
        let err = parse_response(r#"{"class": "huh", "reasoning": "x"}"#).unwrap_err();
        assert!(err.contains("unknown class"));
    }

    #[test]
    fn parse_rejects_missing_class() {
        let err = parse_response(r#"{"reasoning": "x"}"#).unwrap_err();
        assert!(err.contains("no class field"));
    }

    #[test]
    fn cache_key_stable_same_inputs() {
        let a = cache_key("gpt-5-mini", "abc123");
        let b = cache_key("gpt-5-mini", "abc123");
        assert_eq!(a, b);
    }

    #[test]
    fn cache_key_changes_with_model() {
        let a = cache_key("gpt-5-mini", "abc123");
        let b = cache_key("gpt-5", "abc123");
        assert_ne!(a, b);
    }

    #[test]
    fn slice_lines_inclusive() {
        let c = "a\nb\nc\nd\ne";
        assert_eq!(slice_lines(c, 2, 4), "b\nc\nd");
    }

    #[test]
    fn slice_lines_clamps_end() {
        let c = "a\nb\nc";
        assert_eq!(slice_lines(c, 2, 99), "b\nc");
    }

    #[test]
    fn collect_imports_filters() {
        let content = "import os\nfrom foo import bar\nprint('hi')\nimport sys\n";
        let out = collect_imports(content);
        assert!(out.contains("import os"));
        assert!(out.contains("from foo import bar"));
        assert!(out.contains("import sys"));
        assert!(!out.contains("print"));
    }
}
