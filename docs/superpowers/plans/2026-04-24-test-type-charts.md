# Test-type analytics charts — implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Redesign `/orgs/{slug}/analytics/tests` to put `test_class` (unit/integration/e2e/other) at the center of the narrative, exposing the LLM-classifier × AI-attribution combo as the headline differentiator.

**Architecture:** Extend `get_analytics_test_cases` handler (`crates/tracevault-server/src/api/test_cases.rs`) with 3 new response fields (`totals_by_class`, `ai_totals_by_class`, `classification_coverage`), `by_class` nested fields on `time_series[]` and `by_repo[]`, and drop `top_files`. Rewrite `/analytics/tests/+page.svelte` with new TS interfaces, new color palette, and 6-chart layout (summary → cumulative headline → AI vs Human fingerprint → type growth + AI share trend per type → AI share by type + top repos type profile → top authors). All SQL changes are additive to existing queries via `CASE ... END AS klass` expressions; no migrations.

**Tech Stack:** Rust (axum + sqlx), Svelte 5, Chart.js, PostgreSQL. Spec: `docs/superpowers/specs/2026-04-24-test-type-charts-design.md`.

**No TDD** — per user preference and hackathon posture, we push the full vertical slice and verify manually in the dev server. No backend integration test is added in this plan; the existing CI (`cargo check` + `cargo clippy`) is the compile-level safety net.

---

## File structure (touched files)

- Modify: `crates/tracevault-server/src/api/test_cases.rs` — response structs + handler body (lines ~196–508).
- Modify: `web/src/routes/orgs/[slug]/analytics/tests/+page.svelte` — TS interfaces, chart helpers, template.

No new files. No migrations. No env/config changes.

---

### Task 1: Backend — add new response types, extend existing

**Files:**
- Modify: `crates/tracevault-server/src/api/test_cases.rs` (lines ~196–251).

- [ ] **Step 1: Add new class-related structs and extend existing response types.**

Locate the block starting at `#[derive(Debug, Serialize, Default, Clone)] pub struct TestCaseTotals` (around line 196). Replace the full block of analytics types (through `pub struct TestCaseAnalyticsResponse`) with:

```rust
#[derive(Debug, Serialize, Default, Clone)]
pub struct TestCaseTotals {
    pub added: i64,
    pub modified: i64,
    pub deleted: i64,
}

#[derive(Debug, Serialize, Default, Clone)]
pub struct TestCaseByType {
    pub added: i64,
    pub modified: i64,
    pub deleted: i64,
}

#[derive(Debug, Serialize, Default, Clone)]
pub struct TestClassCounts {
    pub unit: TestCaseByType,
    pub integration: TestCaseByType,
    pub e2e: TestCaseByType,
    pub other: TestCaseByType,
    pub unclassified: TestCaseByType,
}

#[derive(Debug, Serialize, Default, Clone)]
pub struct TestClassWithAi {
    pub total: i64,
    pub ai_total: i64,
}

#[derive(Debug, Serialize, Default, Clone)]
pub struct TestClassTimeBuckets {
    pub unit: TestClassWithAi,
    pub integration: TestClassWithAi,
    pub e2e: TestClassWithAi,
    pub other: TestClassWithAi,
    pub unclassified: TestClassWithAi,
}

#[derive(Debug, Serialize, Default, Clone)]
pub struct TestClassTotals {
    pub unit: i64,
    pub integration: i64,
    pub e2e: i64,
    pub other: i64,
    pub unclassified: i64,
}

#[derive(Debug, Serialize, Default, Clone)]
pub struct ClassificationCoverage {
    pub classified: i64,
    pub pending: i64,
    pub failed: i64,
    pub total: i64,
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
    pub by_class: TestClassTimeBuckets,
}

#[derive(Debug, Serialize, Clone)]
pub struct TestCaseByRepoEntry {
    pub repo: String,
    pub ai: TestCaseByType,
    pub human: TestCaseByType,
    pub by_class: TestClassTotals,
}

#[derive(Debug, Serialize, Clone)]
pub struct TestCaseByAuthorEntry {
    pub author: String,
    pub ai: TestCaseByType,
    pub human: TestCaseByType,
}

#[derive(Debug, Serialize)]
pub struct TestCaseAnalyticsResponse {
    pub totals: TestCaseTotals,
    pub ai_totals: TestCaseTotals,
    pub totals_by_class: TestClassCounts,
    pub ai_totals_by_class: TestClassCounts,
    pub classification_coverage: ClassificationCoverage,
    pub time_series: Vec<TestCaseWeekBucket>,
    pub by_repo: Vec<TestCaseByRepoEntry>,
    pub by_author: Vec<TestCaseByAuthorEntry>,
}
```

**Remove** the `TestCaseTopFileEntry` struct (previously near line 235) and the `top_files` field on `TestCaseAnalyticsResponse`. Nothing in the rest of the codebase references `TestCaseTopFileEntry` outside this file (verify with `grep -rn TestCaseTopFileEntry crates/ web/`), so the struct can be deleted entirely.

- [ ] **Step 2: Compile-check (expect handler body errors — handler still references old fields).**

Run:
```
cargo check -p tracevault-server
```

Expected: errors in `get_analytics_test_cases` about missing `top_files` binding, missing `by_class` fields on `TestCaseWeekBucket`/`TestCaseByRepoEntry`, and about `TestCaseAnalyticsResponse` initialization. These are fixed in Tasks 2–5.

- [ ] **Step 3: Do not commit yet.** Handler is in an intermediate state. We commit after Task 5 (first green build).

---

### Task 2: Backend — rewrite totals query + classification_coverage

**Files:**
- Modify: `crates/tracevault-server/src/api/test_cases.rs` — the body of `get_analytics_test_cases`, starting around line 257 (totals query) and within the same handler we'll add a new coverage query.

- [ ] **Step 1: Add a helper mapping a class string to a mutable bucket. Place it just above `fn get_analytics_test_cases` (near line 252).**

```rust
fn class_counts_bucket_mut<'a>(
    counts: &'a mut TestClassCounts,
    klass: &str,
) -> &'a mut TestCaseByType {
    match klass {
        "unit" => &mut counts.unit,
        "integration" => &mut counts.integration,
        "e2e" => &mut counts.e2e,
        "other" => &mut counts.other,
        _ => &mut counts.unclassified,
    }
}

fn add_change(bucket: &mut TestCaseByType, change_type: &str, count: i64) {
    match change_type {
        "A" => bucket.added += count,
        "M" => bucket.modified += count,
        "D" => bucket.deleted += count,
        _ => {}
    }
}

fn add_change_totals(totals: &mut TestCaseTotals, change_type: &str, count: i64) {
    match change_type {
        "A" => totals.added += count,
        "M" => totals.modified += count,
        "D" => totals.deleted += count,
        _ => {}
    }
}
```

- [ ] **Step 2: Replace the existing totals query block (lines ~259–302) with the class-aware version.**

The existing block selects `ctc.change_type, ctc.ai_attributed, COUNT(*)` and iterates into `totals`/`ai_totals`. Replace with:

```rust
    // Aggregate totals by class + change_type + ai_attributed in one pass.
    let totals_rows = sqlx::query_as::<_, (String, String, bool, i64)>(
        "SELECT CASE WHEN ctc.classification_status = 'classified'
                     THEN COALESCE(ctc.test_class, 'unclassified')
                     ELSE 'unclassified' END AS klass,
                ctc.change_type,
                ctc.ai_attributed,
                COUNT(*)
         FROM commit_test_cases ctc
         JOIN commits c ON c.id = ctc.commit_id
         JOIN repos r   ON r.id = c.repo_id
         WHERE r.org_id = $1
           AND ($2::TEXT IS NULL OR r.name = $2)
           AND ($3::TIMESTAMPTZ IS NULL OR c.committed_at >= $3)
           AND ($4::TIMESTAMPTZ IS NULL OR c.committed_at <= $4)
         GROUP BY klass, ctc.change_type, ctc.ai_attributed",
    )
    .bind(auth.org_id)
    .bind(&q.repo)
    .bind(q.from)
    .bind(q.to)
    .fetch_all(&state.pool)
    .await?;

    let mut totals = TestCaseTotals::default();
    let mut ai_totals = TestCaseTotals::default();
    let mut totals_by_class = TestClassCounts::default();
    let mut ai_totals_by_class = TestClassCounts::default();

    for (klass, change_type, ai, count) in totals_rows {
        add_change_totals(&mut totals, &change_type, count);
        if ai {
            add_change_totals(&mut ai_totals, &change_type, count);
        }
        let by = class_counts_bucket_mut(&mut totals_by_class, &klass);
        add_change(by, &change_type, count);
        if ai {
            let ai_by = class_counts_bucket_mut(&mut ai_totals_by_class, &klass);
            add_change(ai_by, &change_type, count);
        }
    }
```

- [ ] **Step 3: Add the classification_coverage query directly after the totals block.**

```rust
    // Classification coverage over the same predicate window.
    let coverage_rows = sqlx::query_as::<_, (String, i64)>(
        "SELECT ctc.classification_status, COUNT(*)
         FROM commit_test_cases ctc
         JOIN commits c ON c.id = ctc.commit_id
         JOIN repos r   ON r.id = c.repo_id
         WHERE r.org_id = $1
           AND ($2::TEXT IS NULL OR r.name = $2)
           AND ($3::TIMESTAMPTZ IS NULL OR c.committed_at >= $3)
           AND ($4::TIMESTAMPTZ IS NULL OR c.committed_at <= $4)
         GROUP BY ctc.classification_status",
    )
    .bind(auth.org_id)
    .bind(&q.repo)
    .bind(q.from)
    .bind(q.to)
    .fetch_all(&state.pool)
    .await?;

    let mut classification_coverage = ClassificationCoverage::default();
    for (status, count) in coverage_rows {
        classification_coverage.total += count;
        match status.as_str() {
            "classified" => classification_coverage.classified = count,
            "pending" => classification_coverage.pending = count,
            "failed" => classification_coverage.failed = count,
            _ => {}
        }
    }
```

- [ ] **Step 4: Do not commit yet.** Time_series and by_repo still broken. Proceed to Task 3.

---

### Task 3: Backend — extend `time_series` with `by_class`

**Files:**
- Modify: `crates/tracevault-server/src/api/test_cases.rs` — the weekly time-series block, around lines 304–366.

- [ ] **Step 1: Add helper for `TestClassTimeBuckets` just below `class_counts_bucket_mut` (see Task 2, Step 1).**

```rust
fn class_time_bucket_mut<'a>(
    b: &'a mut TestClassTimeBuckets,
    klass: &str,
) -> &'a mut TestClassWithAi {
    match klass {
        "unit" => &mut b.unit,
        "integration" => &mut b.integration,
        "e2e" => &mut b.e2e,
        "other" => &mut b.other,
        _ => &mut b.unclassified,
    }
}
```

- [ ] **Step 2: Replace the existing weekly query + aggregation block (~304–366) with:**

```rust
    // Weekly time series: week × klass × change_type × ai_attributed.
    let weekly = sqlx::query_as::<
        _,
        (chrono::DateTime<chrono::Utc>, String, String, bool, i64),
    >(
        "SELECT date_trunc('week', c.committed_at) AS week_start,
                CASE WHEN ctc.classification_status = 'classified'
                     THEN COALESCE(ctc.test_class, 'unclassified')
                     ELSE 'unclassified' END AS klass,
                ctc.change_type,
                ctc.ai_attributed,
                COUNT(*) AS cnt
         FROM commit_test_cases ctc
         JOIN commits c ON c.id = ctc.commit_id
         JOIN repos r   ON r.id = c.repo_id
         WHERE r.org_id = $1
           AND c.committed_at IS NOT NULL
           AND ($2::TEXT IS NULL OR r.name = $2)
           AND ($3::TIMESTAMPTZ IS NULL OR c.committed_at >= $3)
           AND ($4::TIMESTAMPTZ IS NULL OR c.committed_at <= $4)
         GROUP BY week_start, klass, ctc.change_type, ctc.ai_attributed
         ORDER BY week_start ASC",
    )
    .bind(auth.org_id)
    .bind(&q.repo)
    .bind(q.from)
    .bind(q.to)
    .fetch_all(&state.pool)
    .await?;

    let mut series: Vec<TestCaseWeekBucket> = Vec::new();
    for (week_start, klass, change_type, ai, count) in weekly {
        let key = week_start.format("%Y-%m-%d").to_string();
        let idx = match series.iter().position(|b| b.week_start == key) {
            Some(i) => i,
            None => {
                series.push(TestCaseWeekBucket {
                    week_start: key.clone(),
                    added: 0,
                    modified: 0,
                    deleted: 0,
                    ai_added: 0,
                    ai_modified: 0,
                    ai_deleted: 0,
                    by_class: TestClassTimeBuckets::default(),
                });
                series.len() - 1
            }
        };
        let bucket = &mut series[idx];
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
        let cb = class_time_bucket_mut(&mut bucket.by_class, &klass);
        cb.total += count;
        if ai {
            cb.ai_total += count;
        }
    }
```

Note the `series.iter().position(...)` pattern replaces `iter_mut().find(...)`+`last_mut().unwrap()` — clippy-friendlier and avoids the `Some/None` dance when we also need an index.

- [ ] **Step 3: Do not commit yet.** Proceed to Task 4.

---

### Task 4: Backend — extend `by_repo` with `by_class`

**Files:**
- Modify: `crates/tracevault-server/src/api/test_cases.rs` — the `by_repo` block, around lines 369–409.

- [ ] **Step 1: Add a helper for `TestClassTotals` mapping, below the two helpers added in Tasks 2–3.**

```rust
fn class_totals_bucket_mut<'a>(t: &'a mut TestClassTotals, klass: &str) -> &'a mut i64 {
    match klass {
        "unit" => &mut t.unit,
        "integration" => &mut t.integration,
        "e2e" => &mut t.e2e,
        "other" => &mut t.other,
        _ => &mut t.unclassified,
    }
}
```

- [ ] **Step 2: Replace the existing `by_repo` block with the class-aware version.**

```rust
    // --- by_repo (top 10 by total test-case changes) ---
    let by_repo_rows = sqlx::query_as::<_, (String, String, String, bool, i64)>(
        "SELECT r.name,
                CASE WHEN ctc.classification_status = 'classified'
                     THEN COALESCE(ctc.test_class, 'unclassified')
                     ELSE 'unclassified' END AS klass,
                ctc.change_type,
                ctc.ai_attributed,
                COUNT(*)
         FROM commit_test_cases ctc
         JOIN commits c ON c.id = ctc.commit_id
         JOIN repos r   ON r.id = c.repo_id
         WHERE r.org_id = $1
           AND ($2::TEXT IS NULL OR r.name = $2)
           AND ($3::TIMESTAMPTZ IS NULL OR c.committed_at >= $3)
           AND ($4::TIMESTAMPTZ IS NULL OR c.committed_at <= $4)
         GROUP BY r.name, klass, ctc.change_type, ctc.ai_attributed",
    )
    .bind(auth.org_id)
    .bind(&q.repo)
    .bind(q.from)
    .bind(q.to)
    .fetch_all(&state.pool)
    .await?;

    let mut by_repo: Vec<TestCaseByRepoEntry> = Vec::new();
    for (repo_name, klass, change_type, ai, count) in by_repo_rows {
        let idx = match by_repo.iter().position(|e| e.repo == repo_name) {
            Some(i) => i,
            None => {
                by_repo.push(TestCaseByRepoEntry {
                    repo: repo_name.clone(),
                    ai: TestCaseByType::default(),
                    human: TestCaseByType::default(),
                    by_class: TestClassTotals::default(),
                });
                by_repo.len() - 1
            }
        };
        let entry = &mut by_repo[idx];
        let bucket = if ai { &mut entry.ai } else { &mut entry.human };
        add_change(bucket, &change_type, count);
        *class_totals_bucket_mut(&mut entry.by_class, &klass) += count;
    }
    by_repo.sort_by(|a, b| entry_total(&b.ai, &b.human).cmp(&entry_total(&a.ai, &a.human)));
    by_repo.truncate(10);
```

- [ ] **Step 3: Do not commit yet.** `by_author` is unchanged; `top_files` removal and final response construction are next.

---

### Task 5: Backend — delete `top_files` block, assemble response, green build, commit

**Files:**
- Modify: `crates/tracevault-server/src/api/test_cases.rs` — lines ~411–506 (by_author block stays; top_files block + final `Ok(Json(...))` needs update).

- [ ] **Step 1: Keep the `by_author` block as-is** (lines ~411–455). No changes. It ends with `by_author.truncate(10);`.

- [ ] **Step 2: Delete the `top_files` block entirely** — from the comment `// --- top_files ---` through `top_files.truncate(10);` (around lines ~457–498).

- [ ] **Step 3: Replace the final `Ok(Json(TestCaseAnalyticsResponse { ... }))` expression with:**

```rust
    Ok(Json(TestCaseAnalyticsResponse {
        totals,
        ai_totals,
        totals_by_class,
        ai_totals_by_class,
        classification_coverage,
        time_series: series,
        by_repo,
        by_author,
    }))
```

- [ ] **Step 4: Verify full build.**

Run, from repo root:
```
cargo fmt
cargo check -p tracevault-server
cargo clippy -p tracevault-server --all-targets -- -D warnings
```
Expected: no errors, no new clippy warnings.

- [ ] **Step 5: Smoke-test the endpoint manually against the running dev stack.**

With the dev stack already running (`docker compose up` is the user's normal workflow), rebuild the server image and hit the endpoint. If the user runs the server via `cargo run` locally, just restart it. Use their existing auth cookie from the browser, or an API key.

Example curl (substitute slug + auth):
```
curl -s 'http://localhost:8080/api/v1/orgs/<slug>/analytics/test-cases' \
     -H 'Cookie: <session cookie>' | jq '{totals_by_class, ai_totals_by_class, classification_coverage, sample_week: .time_series[0], sample_repo: .by_repo[0]}'
```

Expected: JSON contains `totals_by_class`, `ai_totals_by_class`, `classification_coverage`, `time_series[0].by_class`, `by_repo[0].by_class`. No `top_files` key.

If server is started inside docker-compose, rebuild the container per the project's usual workflow (inspect `docker-compose.yml` for the server service — do not invent new commands).

- [ ] **Step 6: Commit.**

```
git add crates/tracevault-server/src/api/test_cases.rs
git commit -m "feat(test-analytics): expose test-class breakdown in analytics endpoint

Add totals_by_class, ai_totals_by_class, classification_coverage, and
by_class fields on time_series/by_repo. Drop top_files from the response."
```

---

### Task 6: Frontend — update TS interfaces

**Files:**
- Modify: `web/src/routes/orgs/[slug]/analytics/tests/+page.svelte` (the `<script lang="ts">` block, interfaces at lines ~35–51).

- [ ] **Step 1: Replace the whole interface declarations block with the new shape.**

Find (around line 35):
```ts
interface ByType { added: number; modified: number; deleted: number; }
interface ByRepo { repo: string; ai: ByType; human: ByType; }
interface ByAuthor { author: string; ai: ByType; human: ByType; }
interface TopFile { file_path: string; ai: number; human: number; total: number; }
interface WeekBucket {
    week_start: string;
    added: number; modified: number; deleted: number;
    ai_added: number; ai_modified: number; ai_deleted: number;
}
interface TestAnalyticsResponse {
    totals: ByType;
    ai_totals: ByType;
    time_series: WeekBucket[];
    by_repo: ByRepo[];
    by_author: ByAuthor[];
    top_files: TopFile[];
}
```

Replace with:
```ts
type TestClassKey = 'unit' | 'integration' | 'e2e' | 'other' | 'unclassified';

interface ByType { added: number; modified: number; deleted: number; }

interface ClassCounts {
    unit: ByType;
    integration: ByType;
    e2e: ByType;
    other: ByType;
    unclassified: ByType;
}

interface ClassWithAi { total: number; ai_total: number; }

interface ClassTimeBuckets {
    unit: ClassWithAi;
    integration: ClassWithAi;
    e2e: ClassWithAi;
    other: ClassWithAi;
    unclassified: ClassWithAi;
}

interface ClassTotals {
    unit: number;
    integration: number;
    e2e: number;
    other: number;
    unclassified: number;
}

interface ClassificationCoverage {
    classified: number;
    pending: number;
    failed: number;
    total: number;
}

interface WeekBucket {
    week_start: string;
    added: number; modified: number; deleted: number;
    ai_added: number; ai_modified: number; ai_deleted: number;
    by_class: ClassTimeBuckets;
}

interface ByRepo {
    repo: string;
    ai: ByType;
    human: ByType;
    by_class: ClassTotals;
}

interface ByAuthor { author: string; ai: ByType; human: ByType; }

interface TestAnalyticsResponse {
    totals: ByType;
    ai_totals: ByType;
    totals_by_class: ClassCounts;
    ai_totals_by_class: ClassCounts;
    classification_coverage: ClassificationCoverage;
    time_series: WeekBucket[];
    by_repo: ByRepo[];
    by_author: ByAuthor[];
}
```

- [ ] **Step 2: Replace the color constants block** (lines ~53–56):

```ts
const AI_COLOR = '#8b5cf6';
const HUMAN_COLOR = '#10b981';
const MODIFIED_COLOR = '#f59e0b';
const DELETED_COLOR = '#ef4444';
```

With:
```ts
const AI_COLOR = '#8b5cf6';
const HUMAN_COLOR = '#10b981';

const CLASS_COLORS: Record<TestClassKey, string> = {
    unit: '#3b82f6',          // blue
    integration: '#14b8a6',   // teal (avoids clash with AI violet)
    e2e: '#f59e0b',           // amber
    other: '#64748b',         // slate
    unclassified: '#cbd5e1'   // light slate
};

const CLASS_LABEL: Record<TestClassKey, string> = {
    unit: 'Unit',
    integration: 'Integration',
    e2e: 'E2E',
    other: 'Other',
    unclassified: 'Unclassified'
};

const CLASS_ORDER: TestClassKey[] = ['unit', 'integration', 'e2e', 'other', 'unclassified'];
```

Rationale: spec section 4.2 flagged a violet clash between `AI` and `integration`. We resolve now by choosing teal for `integration`. `MODIFIED_COLOR`/`DELETED_COLOR` are no longer used (weekly contributions chart is being removed in Task 11).

- [ ] **Step 3: Do not commit yet.** Template will reference these new types in subsequent tasks.

---

### Task 7: Frontend — rewrite summary strip

**Files:**
- Modify: `web/src/routes/orgs/[slug]/analytics/tests/+page.svelte` — summary strip template (roughly lines ~290–321) plus supporting derived helpers in the `<script>` block.

- [ ] **Step 1: Delete the `topContributor()` helper** (around lines ~77–85) — it is no longer used.

- [ ] **Step 2: Add new helpers near the top of the `<script>` block (below existing derived values, above the existing `chartData` helpers).**

```ts
function sumByType(b: ByType): number {
    return b.added + b.modified + b.deleted;
}

function classTotal(counts: ClassCounts, key: TestClassKey): number {
    return sumByType(counts[key]);
}

function pyramidBreakdown(d: TestAnalyticsResponse): { key: TestClassKey; count: number; pct: number }[] {
    const parts = CLASS_ORDER.map((key) => ({
        key,
        count: classTotal(d.totals_by_class, key)
    }));
    const total = parts.reduce((acc, p) => acc + p.count, 0);
    return parts.map((p) => ({ ...p, pct: total > 0 ? (p.count / total) * 100 : 0 }));
}

function coveragePct(c: ClassificationCoverage): number {
    return c.total > 0 ? Math.round((c.classified / c.total) * 100) : 0;
}
```

- [ ] **Step 3: Replace the summary strip template block.**

Find the existing block (around lines ~291–321, the `<div class="border-border overflow-hidden rounded-lg border">` with the 4 grid tiles). Replace with:

```svelte
<!-- Summary strip -->
<div class="border-border overflow-hidden rounded-lg border">
    <div class="grid grid-cols-2 gap-px sm:grid-cols-4">
        <div class="bg-background p-3 text-center">
            <div class="text-muted-foreground text-[11px] uppercase tracking-wide">
                Total changes<HelpTip text="Total test case additions, modifications, and deletions in range." />
            </div>
            <div class="mt-1 text-lg font-semibold">{fmtNum(totalAll)}</div>
        </div>
        <div class="bg-background p-3 text-center">
            <div class="text-muted-foreground text-[11px] uppercase tracking-wide">
                AI-written<HelpTip text="Test cases attributed to AI assistance (confidence > 0.5)." />
            </div>
            <div class="mt-1 text-lg font-semibold" style="color: {AI_COLOR}">
                {fmtNum(aiTotalAll)} <span class="text-sm">· {aiPct}%</span>
            </div>
        </div>
        <div class="bg-background p-3 text-center">
            <div class="text-muted-foreground text-[11px] uppercase tracking-wide">
                Classification coverage<HelpTip text="Share of test cases the LLM classifier has processed." />
            </div>
            <div class="mt-1 text-lg font-semibold">
                {coveragePct(data.classification_coverage)}%
            </div>
            <div class="text-muted-foreground text-[11px]">
                {fmtNum(data.classification_coverage.classified)} of {fmtNum(data.classification_coverage.total)} classified
            </div>
        </div>
        <div class="bg-background p-3 text-center">
            <div class="text-muted-foreground text-[11px] uppercase tracking-wide">
                Test pyramid<HelpTip text="Distribution of classified test cases across unit / integration / e2e / other." />
            </div>
            {#if totalAll > 0}
                <div class="mx-auto mt-2 flex h-2 w-full overflow-hidden rounded">
                    {#each pyramidBreakdown(data) as part}
                        {#if part.pct > 0}
                            <div
                                style="width: {part.pct}%; background: {CLASS_COLORS[part.key]}"
                                title="{CLASS_LABEL[part.key]}: {fmtNum(part.count)} ({Math.round(part.pct)}%)"
                            ></div>
                        {/if}
                    {/each}
                </div>
                <div class="text-muted-foreground mt-1 text-[11px]">
                    {#each pyramidBreakdown(data).slice(0, 3) as part, i}{i > 0 ? ' · ' : ''}<span style="color: {CLASS_COLORS[part.key]}">{CLASS_LABEL[part.key].slice(0, 1)}</span> {Math.round(part.pct)}%{/each}
                </div>
            {:else}
                <div class="mt-2 text-sm">—</div>
            {/if}
        </div>
    </div>
</div>
```

Note: the `pyramid mini` tile renders a mini horizontal stacked bar with 5 colored segments + a short textual summary of the top 3 classes (`U 60% · I 25% · E 10%`).

- [ ] **Step 4: Do not commit yet.** Remaining layout changes in Tasks 8–11.

---

### Task 8: Frontend — add fingerprint chart (AI vs Human × type)

**Files:**
- Modify: `web/src/routes/orgs/[slug]/analytics/tests/+page.svelte` — add a new chart block between the headline chart and the time grid.

- [ ] **Step 1: Add helper functions in the `<script>` block** (near the other `*ChartData` helpers):

```ts
function fingerprintRowPct(d: TestAnalyticsResponse, kind: 'ai' | 'human'): Record<TestClassKey, number> {
    const rowCounts = CLASS_ORDER.map((key) => {
        const aiCount = classTotal(d.ai_totals_by_class, key);
        const humanCount = classTotal(d.totals_by_class, key) - aiCount;
        return { key, count: kind === 'ai' ? aiCount : humanCount };
    });
    const total = rowCounts.reduce((a, b) => a + b.count, 0);
    const out = { unit: 0, integration: 0, e2e: 0, other: 0, unclassified: 0 } as Record<TestClassKey, number>;
    for (const r of rowCounts) {
        out[r.key] = total > 0 ? (r.count / total) * 100 : 0;
    }
    return out;
}

function fingerprintData(d: TestAnalyticsResponse) {
    const aiRow = fingerprintRowPct(d, 'ai');
    const humanRow = fingerprintRowPct(d, 'human');
    const aiAbs = CLASS_ORDER.map((k) => classTotal(d.ai_totals_by_class, k));
    const humanAbs = CLASS_ORDER.map((k) => classTotal(d.totals_by_class, k) - classTotal(d.ai_totals_by_class, k));
    return {
        labels: ['AI', 'Human'],
        datasets: CLASS_ORDER.map((key, idx) => ({
            label: CLASS_LABEL[key],
            data: [aiRow[key], humanRow[key]],
            // stash absolute counts for tooltip
            _abs: [aiAbs[idx], humanAbs[idx]],
            backgroundColor: CLASS_COLORS[key],
            stack: 'x',
            borderWidth: 0
        }))
    };
}

function dominantClass(d: TestAnalyticsResponse, kind: 'ai' | 'human'): { key: TestClassKey; pct: number } {
    const row = fingerprintRowPct(d, kind);
    let best: TestClassKey = 'unit';
    for (const k of CLASS_ORDER) {
        if (row[k] > row[best]) {
            best = k;
        }
    }
    return { key: best, pct: Math.round(row[best]) };
}

function fingerprintCaption(d: TestAnalyticsResponse): string {
    const classified = d.classification_coverage.classified;
    if (classified === 0) {
        return 'Classification pending — come back after the LLM processes the commits in range.';
    }
    const aiDom = dominantClass(d, 'ai');
    const humanDom = dominantClass(d, 'human');
    const aiPart = aiTotalAll > 0
        ? `AI writes ${aiDom.pct}% ${CLASS_LABEL[aiDom.key].toLowerCase()} tests`
        : 'No AI-written tests in range';
    const humanPart = humanTotalAll > 0
        ? `humans: ${humanDom.pct}% ${CLASS_LABEL[humanDom.key].toLowerCase()}`
        : 'no human-written tests in range';
    return `${aiPart}; ${humanPart}.`;
}
```

- [ ] **Step 2: Insert the fingerprint chart into the template, immediately after the existing "Headline: cumulative AI vs Human" block (just before the "Time grid" section).**

Find (around lines ~323–349, the div containing `<h4 class="mb-2 text-sm font-semibold">Cumulative test cases: AI vs Human` …). Right after its closing `</div>`, insert:

```svelte
<!-- Fingerprint: AI vs Human × test type -->
<div class="border-border rounded-lg border p-3">
    <h4 class="mb-2 text-sm font-semibold">
        AI vs Human — test type fingerprint
        <HelpTip text="How AI-written and human-written test cases distribute across unit/integration/e2e/other, normalized per row." />
    </h4>
    {#if data.classification_coverage.classified > 0 && totalAll > 0}
        <div style="height: 180px">
            <Chart
                type="bar"
                data={fingerprintData(data)}
                options={{
                    responsive: true,
                    maintainAspectRatio: false,
                    indexAxis: 'y',
                    scales: {
                        x: { stacked: true, min: 0, max: 100, ticks: { callback: (v: any) => v + '%' } },
                        y: { stacked: true }
                    },
                    plugins: {
                        legend: { position: 'bottom', labels: { boxWidth: 12, font: { size: 11 } } },
                        tooltip: {
                            callbacks: {
                                label: (ctx: any) => {
                                    const pct = Math.round(ctx.parsed.x || 0);
                                    const abs = ctx.dataset._abs?.[ctx.dataIndex] ?? 0;
                                    return `${ctx.dataset.label}: ${pct}% (${abs} cases)`;
                                }
                            }
                        }
                    }
                } as any}
            />
        </div>
        <p class="text-muted-foreground mt-2 text-center text-xs">
            {fingerprintCaption(data)}
        </p>
    {:else}
        <p class="text-muted-foreground text-sm">
            {data.classification_coverage.total === 0 ? 'No data' : 'Classification pending'}
        </p>
    {/if}
</div>
```

- [ ] **Step 3: Do not commit yet.** Continue to Task 9.

---

### Task 9: Frontend — rewrite the time grid (type growth + AI share trend per type)

**Files:**
- Modify: `web/src/routes/orgs/[slug]/analytics/tests/+page.svelte` — replace both children of the existing `<!-- Time grid -->` `<div class="grid ...">` (lines ~351–392).

- [ ] **Step 1: Remove the `aiShareTrendData` helper** (around lines ~133–152) and the `weeklyContribData` helper (around lines ~154–184). Both are replaced below.

- [ ] **Step 2: Add the new helpers in the `<script>` block:**

```ts
const TYPE_GROWTH_CLASSES: TestClassKey[] = ['unit', 'integration', 'e2e', 'other', 'unclassified'];
const TREND_CLASSES: TestClassKey[] = ['unit', 'integration', 'e2e', 'other'];

function typeGrowthData(d: TestAnalyticsResponse) {
    return {
        labels: d.time_series.map((w) => w.week_start),
        datasets: TYPE_GROWTH_CLASSES.map((key) => ({
            label: CLASS_LABEL[key],
            data: d.time_series.map((w) => w.by_class[key].total),
            backgroundColor: CLASS_COLORS[key] + 'cc',
            borderColor: CLASS_COLORS[key],
            fill: 'stack',
            tension: 0.25,
            pointRadius: 0
        }))
    };
}

function aiShareTrendPerTypeData(d: TestAnalyticsResponse) {
    return {
        labels: d.time_series.map((w) => w.week_start),
        datasets: TREND_CLASSES.map((key) => ({
            label: CLASS_LABEL[key],
            data: d.time_series.map((w) => {
                const b = w.by_class[key];
                return b.total > 0 ? Math.round((b.ai_total / b.total) * 100) : null;
            }),
            borderColor: CLASS_COLORS[key],
            backgroundColor: CLASS_COLORS[key] + '22',
            tension: 0.3,
            pointRadius: 2,
            spanGaps: false,
            fill: false
        }))
    };
}
```

- [ ] **Step 3: Replace the Time grid template block.**

Find the existing `<!-- Time grid -->` block (around lines ~351–392) and replace with:

```svelte
<!-- Time grid -->
<div class="grid gap-4 lg:grid-cols-2">
    <div class="border-border rounded-lg border p-3">
        <h4 class="mb-2 text-sm font-semibold">
            Test type growth over time<HelpTip text="Weekly stacked area of test cases by type." />
        </h4>
        {#if data.time_series.length > 0}
            <div style="height: 220px">
                <Chart
                    type="line"
                    data={typeGrowthData(data)}
                    options={{
                        responsive: true,
                        maintainAspectRatio: false,
                        interaction: { mode: 'index', intersect: false },
                        scales: { y: { stacked: true, beginAtZero: true } },
                        plugins: { legend: { position: 'bottom', labels: { boxWidth: 12, font: { size: 11 } } } }
                    } as any}
                />
            </div>
        {:else}
            <p class="text-muted-foreground text-sm">No data</p>
        {/if}
    </div>

    <div class="border-border rounded-lg border p-3">
        <h4 class="mb-2 text-sm font-semibold">
            AI share trend per type<HelpTip text="Percentage of weekly test case changes attributed to AI, split by test class (gaps where no data)." />
        </h4>
        {#if data.time_series.length > 0 && data.classification_coverage.classified > 0}
            <div style="height: 220px">
                <Chart
                    type="line"
                    data={aiShareTrendPerTypeData(data)}
                    options={{
                        responsive: true,
                        maintainAspectRatio: false,
                        scales: { y: { min: 0, max: 100, ticks: { callback: (v: any) => v + '%' } } },
                        plugins: { legend: { position: 'bottom', labels: { boxWidth: 12, font: { size: 11 } } } }
                    } as any}
                />
            </div>
        {:else}
            <p class="text-muted-foreground text-sm">
                {data.classification_coverage.classified === 0 ? 'Classification pending' : 'No data'}
            </p>
        {/if}
    </div>
</div>
```

- [ ] **Step 4: Do not commit yet.** Continue to Task 10.

---

### Task 10: Frontend — rewrite the adoption/repos grid (AI share by type + top repos type profile)

**Files:**
- Modify: `web/src/routes/orgs/[slug]/analytics/tests/+page.svelte` — replace the existing `<!-- People & repos -->` grid (lines ~395–437) and the `<!-- Behavior -->` grid's left card (AMD compare).

- [ ] **Step 1: Remove obsolete helpers.**

- Delete `byRepoChartData` (around lines ~186–205).
- Delete `byAuthorChartData` (around lines ~207–226).
- Delete `amdCompareData` (around lines ~228–248).
- Delete `topFilesChartData` (around lines ~250–269).

`byAuthorChartData` is recreated below (Task 11) in simplified form — we cannot reuse the old one because it is consumed by the "top authors" card which moves to a full-width row.

- [ ] **Step 2: Add new helpers in the `<script>` block:**

```ts
const SHARE_CLASSES: TestClassKey[] = ['unit', 'integration', 'e2e', 'other'];

function aiShareByTypeData(d: TestAnalyticsResponse) {
    const aiAbs = SHARE_CLASSES.map((k) => classTotal(d.ai_totals_by_class, k));
    const humanAbs = SHARE_CLASSES.map((k) => classTotal(d.totals_by_class, k) - classTotal(d.ai_totals_by_class, k));
    const aiPct = SHARE_CLASSES.map((_, i) => {
        const tot = aiAbs[i] + humanAbs[i];
        return tot > 0 ? (aiAbs[i] / tot) * 100 : 0;
    });
    const humanPct = aiPct.map((v) => (aiAbs.length > 0 ? 100 - v : 0));
    return {
        labels: SHARE_CLASSES.map((k) => CLASS_LABEL[k]),
        datasets: [
            {
                label: 'AI',
                data: aiPct,
                _abs: aiAbs,
                backgroundColor: AI_COLOR,
                stack: 'x',
                borderWidth: 0
            },
            {
                label: 'Human',
                data: humanPct,
                _abs: humanAbs,
                backgroundColor: HUMAN_COLOR,
                stack: 'x',
                borderWidth: 0
            }
        ]
    };
}

function byRepoTypeProfileData(d: TestAnalyticsResponse) {
    const rows = d.by_repo;
    const pctMatrix = rows.map((r) => {
        const total = CLASS_ORDER.reduce((a, k) => a + r.by_class[k], 0);
        return CLASS_ORDER.map((k) => (total > 0 ? (r.by_class[k] / total) * 100 : 0));
    });
    const absMatrix = rows.map((r) => CLASS_ORDER.map((k) => r.by_class[k]));
    return {
        labels: rows.map((r) => short(r.repo, 24)),
        datasets: CLASS_ORDER.map((key, idx) => ({
            label: CLASS_LABEL[key],
            data: pctMatrix.map((row) => row[idx]),
            _abs: absMatrix.map((row) => row[idx]),
            backgroundColor: CLASS_COLORS[key],
            stack: 'x',
            borderWidth: 0
        }))
    };
}
```

- [ ] **Step 3: Replace the `<!-- People & repos -->` and `<!-- Behavior -->` grid blocks (both of them, lines ~395–481) with a single combined grid:**

```svelte
<!-- Adoption & repos -->
<div class="grid gap-4 lg:grid-cols-2">
    <div class="border-border rounded-lg border p-3">
        <h4 class="mb-2 text-sm font-semibold">
            AI share by test type<HelpTip text="Within each test class, what share of changes is AI vs Human." />
        </h4>
        {#if totalAll > 0 && data.classification_coverage.classified > 0}
            <div style="height: 220px">
                <Chart
                    type="bar"
                    data={aiShareByTypeData(data)}
                    options={{
                        responsive: true,
                        maintainAspectRatio: false,
                        indexAxis: 'y',
                        scales: {
                            x: { stacked: true, min: 0, max: 100, ticks: { callback: (v: any) => v + '%' } },
                            y: { stacked: true }
                        },
                        plugins: {
                            legend: { position: 'bottom', labels: { boxWidth: 12, font: { size: 11 } } },
                            tooltip: {
                                callbacks: {
                                    label: (ctx: any) => {
                                        const pct = Math.round(ctx.parsed.x || 0);
                                        const abs = ctx.dataset._abs?.[ctx.dataIndex] ?? 0;
                                        return `${ctx.dataset.label}: ${pct}% (${abs} cases)`;
                                    }
                                }
                            }
                        }
                    } as any}
                />
            </div>
        {:else}
            <p class="text-muted-foreground text-sm">
                {data.classification_coverage.classified === 0 ? 'Classification pending' : 'No data'}
            </p>
        {/if}
    </div>

    <div class="border-border rounded-lg border p-3">
        <h4 class="mb-2 text-sm font-semibold">
            Top repos — type profile<HelpTip text="Top 10 repos ranked by total test changes; each bar normalized to 100% and segmented by test class." />
        </h4>
        {#if data.by_repo.length > 0}
            <div style="height: 260px">
                <Chart
                    type="bar"
                    data={byRepoTypeProfileData(data)}
                    options={{
                        responsive: true,
                        maintainAspectRatio: false,
                        indexAxis: 'y',
                        scales: {
                            x: { stacked: true, min: 0, max: 100, ticks: { callback: (v: any) => v + '%' } },
                            y: { stacked: true }
                        },
                        plugins: {
                            legend: { position: 'bottom', labels: { boxWidth: 12, font: { size: 11 } } },
                            tooltip: {
                                callbacks: {
                                    label: (ctx: any) => {
                                        const pct = Math.round(ctx.parsed.x || 0);
                                        const abs = ctx.dataset._abs?.[ctx.dataIndex] ?? 0;
                                        return `${ctx.dataset.label}: ${pct}% (${abs} cases)`;
                                    }
                                }
                            }
                        }
                    } as any}
                />
            </div>
        {:else}
            <p class="text-muted-foreground text-sm">No data</p>
        {/if}
    </div>
</div>
```

- [ ] **Step 4: Do not commit yet.** Continue to Task 11.

---

### Task 11: Frontend — top authors full-width row

**Files:**
- Modify: `web/src/routes/orgs/[slug]/analytics/tests/+page.svelte` — add a top-authors row at the bottom of the page, and ensure no leftover references to removed helpers.

- [ ] **Step 1: Add a new `byAuthorTotalsData` helper in the `<script>` block** (simpler version of the previous `byAuthorChartData`):

```ts
function byAuthorTotalsData(d: TestAnalyticsResponse) {
    const rows = d.by_author;
    return {
        labels: rows.map((a) => short(a.author, 28)),
        datasets: [
            {
                label: 'AI',
                data: rows.map((a) => sumByType(a.ai)),
                backgroundColor: AI_COLOR,
                stack: 'x'
            },
            {
                label: 'Human',
                data: rows.map((a) => sumByType(a.human)),
                backgroundColor: HUMAN_COLOR,
                stack: 'x'
            }
        ]
    };
}
```

- [ ] **Step 2: Append the Top authors card at the end of the page, inside the existing outer `<div class="space-y-6">`, just before its closing `</div>`.**

```svelte
<!-- Top authors -->
<div class="border-border rounded-lg border p-3">
    <h4 class="mb-2 text-sm font-semibold">
        Top authors — AI vs Human<HelpTip text="Top 10 authors by total test case changes, split by attribution." />
    </h4>
    {#if data.by_author.length > 0}
        <div style="height: 260px">
            <Chart
                type="bar"
                data={byAuthorTotalsData(data)}
                options={{
                    responsive: true,
                    maintainAspectRatio: false,
                    indexAxis: 'y',
                    scales: { x: { stacked: true, beginAtZero: true }, y: { stacked: true } },
                    plugins: { legend: { position: 'bottom', labels: { boxWidth: 12, font: { size: 11 } } } }
                } as any}
            />
        </div>
    {:else}
        <p class="text-muted-foreground text-sm">No data</p>
    {/if}
</div>
```

- [ ] **Step 3: Remove any now-unused imports/constants.**

Re-read `+page.svelte` top-of-script imports. Ensure:
- `MODIFIED_COLOR`, `DELETED_COLOR` constants are deleted (they were in Task 6 Step 2 but double-check nothing else references them).
- No leftover references to `topFilesChartData`, `amdCompareData`, `weeklyContribData`, `aiShareTrendData` (old single-line version), `byRepoChartData` (old A+M+D version), `byAuthorChartData` (old version) — these were all removed in Tasks 9 + 10.

Run:
```
grep -nE 'topFilesChartData|amdCompareData|weeklyContribData|byRepoChartData|MODIFIED_COLOR|DELETED_COLOR|TopFile\b' web/src/routes/orgs/\[slug\]/analytics/tests/+page.svelte
```
Expected: no matches.

Also ensure `byAuthorChartData` appears only in its new simpler form (the one added in Step 1 is named `byAuthorTotalsData`, so the old name should be gone):
```
grep -n 'byAuthorChartData' web/src/routes/orgs/\[slug\]/analytics/tests/+page.svelte
```
Expected: no matches.

- [ ] **Step 4: Do not commit yet.** Manual verification is the next task.

---

### Task 12: Manual verification, frontend lint, commit, final fmt/check/clippy

**Files:** none further.

- [ ] **Step 1: Start (or restart) the dev stack.**

Follow the project's usual pattern. If docker-compose is already running:
```
docker compose restart server web
```
If the server is run via `cargo run`, restart it; web via `pnpm dev` in `web/` — restart or rely on HMR.

- [ ] **Step 2: Verify in browser at `/orgs/<slug>/analytics/tests`.**

Check visually:
1. Summary strip renders 4 tiles. Pyramid tile shows a colored horizontal mini-bar + 3-class summary line.
2. Cumulative chart (full width) unchanged from before.
3. **Fingerprint** appears between cumulative and time grid. Two horizontal 100% bars (AI and Human) with up to 5 colored segments. Caption reads like `"AI writes 73% unit tests; humans: 42% integration."` (or similar with real data).
4. Time grid: left = stacked area by test class per week; right = up to 4 lines (unit/integration/e2e/other), Y in %.
5. Adoption grid: left = 4 horizontal 100%-stacked bars (unit/integration/e2e/other) with AI (violet) + Human (green); right = up to 10 horizontal 100%-stacked bars per repo, 5-color segments.
6. Top authors row: full-width, AI vs Human stacked horizontal bars.
7. No red error overlays, no console errors in DevTools.

Spot-check edge cases:
- Navigate with a time range filter producing zero test-case changes → every chart renders "No data" / "Classification pending" placeholder; no crash.

- [ ] **Step 3: Frontend lint/typecheck.**

If the project uses `pnpm check` (Svelte-kit's `svelte-check`) — standard in `web/package.json`:
```
cd web && pnpm check
```
Expected: 0 errors, 0 warnings on the modified file. If TS complains about `_abs: ... ` on datasets (Chart.js dataset type strictness), cast the dataset array to `any` at the site (e.g. `datasets: [...] as any`) — already handled via the surrounding `as any` on `options`, but verify. If `svelte-check` isn't set up, skip this step.

- [ ] **Step 4: Backend final checks (project CLAUDE.md mandate).**

```
cargo fmt
cargo check
cargo clippy --all-targets -- -D warnings
```
Expected: all clean.

- [ ] **Step 5: Commit frontend + anything left.**

```
git add web/src/routes/orgs/\[slug\]/analytics/tests/+page.svelte
git commit -m "feat(web): redesign /analytics/tests around test-class fingerprint

Replace AMD compare / weekly contributions / top churned files with:
- AI vs Human × test-type fingerprint (headline after cumulative)
- Test type growth over time (stacked area)
- AI share trend per type (4 lines)
- AI share by type (horizontal stacked)
- Top repos type profile (horizontal stacked by test class)
Add classification coverage + test pyramid tiles to the summary strip."
```

- [ ] **Step 6: (Optional) Browser walkthrough for demo narrative.**

Rehearse the demo flow: open page → cumulative (AI taking over) → fingerprint (AI and humans have distinct profiles) → type growth over time (pyramid evolves) → AI share trend per type (AI moving up the pyramid?) → AI share by type (where AI wins) → top repos / authors.

---

## Self-review

**Spec coverage:**
- §2 zakres: all in-scope items map to tasks — Task 1–5 cover backend structs + queries + coverage + top_files drop; Task 6–11 cover frontend TS types, summary strip, fingerprint, time grid, adoption grid, top authors. No "Rozszerzenie widgetu na overview" is mentioned because that widget already has the `View all →` link (parent spec). ✓
- §3 backend: totals/time_series/by_repo all extended with `klass`, coverage query added, top_files dropped. ✓
- §4 frontend: new color palette (with teal fix for `integration` — spec flagged this as open), all 6 charts present. ✓
- §5 error handling: "No data" / "Classification pending" placeholders implemented in fingerprint, time-grid right, adoption-grid left. ✓
- §6 tests: explicitly skipped per plan intro; user preference + hackathon. ✓
- §7 risks: handled inline (teal, null gaps for trend, zero buckets for growth, honest "unclassified" bucket).
- §8 plan robót: mirrored 1:1 in the task sequence.

**Placeholder scan:** no TBD/TODO/"add appropriate …" found; every code step contains concrete code. Manual-verification steps reference existing tooling (dev server, `pnpm check`, `cargo fmt/check/clippy`).

**Type consistency:**
- `TestClassKey` used in all helpers referencing class arrays ✓
- `CLASS_COLORS`, `CLASS_LABEL`, `CLASS_ORDER` consistent across Tasks 6–11 ✓
- Rust struct field names (`unit`, `integration`, `e2e`, `other`, `unclassified`) match the JSON keys consumed by the frontend (serde default snake_case ⇒ already lowercase ⇒ identical) ✓
- `fingerprintData` uses `CLASS_ORDER`, produces `labels: ['AI', 'Human']` consistent with the two `_abs` array positions ✓
- Existing helpers referenced: `short`, `sumByType`, `classTotal`, `coveragePct`, `pyramidBreakdown` — all defined before first use ✓
- `_abs` property on Chart.js datasets is consumed via `ctx.dataset._abs?.[ctx.dataIndex]` in the matching tooltip callbacks in Tasks 8 and 10 ✓

No gaps identified. Proceeding to execution handoff.
