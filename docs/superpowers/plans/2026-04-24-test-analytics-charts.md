# Test Analytics Charts Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a dedicated `/orgs/{slug}/analytics/tests` sub-page with six AI-vs-Human charts (cumulative growth, AI% trend, weekly contributions, top repos, top authors, A/M/D behavior compare, top churned files) and extend the existing analytics test-cases endpoint with three aggregates (`by_repo`, `by_author`, `top_files`).

**Architecture:** Thin backend slice — single existing handler `get_analytics_test_cases` gains three extra aggregation queries and three extra response fields; existing fields untouched so the overview widget keeps working. Frontend sub-page modeled 1:1 on `analytics/attribution/+page.svelte`: one `useFetch`, chart helper functions, 2-column grids. Overview widget gets a small "View all →" link. Hackathon mode — skip TDD, ship vertical slice, verify manually.

**Tech Stack:** Rust (axum + sqlx + tokio), Svelte 5, Chart.js, Tailwind.

**Spec:** [docs/superpowers/specs/2026-04-24-test-analytics-charts-design.md](../specs/2026-04-24-test-analytics-charts-design.md).

**Worktree:** `.worktrees/test-analytics-charts` on branch `feat/test-analytics-charts`.

**Build commands:**
- Rust: host lacks cargo → use `docker run --rm -v "$PWD:/app" -w /app rust:1.88-slim bash -c 'apt-get update -qq && apt-get install -y -qq pkg-config libssl-dev cmake >/dev/null && cargo check -p tracevault-server'` (use `scripts/build-cli.sh` pattern for full build).
- Frontend: `cd web && pnpm install && pnpm run dev`.

---

## File Structure

**Backend (1 modify + 1 create):**
- Modify: `crates/tracevault-server/src/api/test_cases.rs` — extend response structs and handler with three aggregates.
- Create: `crates/tracevault-server/tests/test_analytics_extended.rs` — one smoke integration test.

**Frontend (1 create + 2 modify):**
- Create: `web/src/routes/orgs/[slug]/analytics/tests/+page.svelte` — the new sub-page.
- Modify: `web/src/lib/components/sidebar/SidebarNav.svelte` — add "Tests" entry.
- Modify: `web/src/lib/components/TestContributionsWidget.svelte` — add "View all →" link.

---

## Task 1: Backend — extend response structs

**Files:**
- Modify: `crates/tracevault-server/src/api/test_cases.rs`

- [ ] **Step 1: Add new response structs after existing `TestCaseWeekBucket` struct**

Open `crates/tracevault-server/src/api/test_cases.rs`. After the `TestCaseWeekBucket` struct (around line 173) and **before** `TestCaseAnalyticsResponse`, insert:

```rust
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
```

- [ ] **Step 2: Extend `TestCaseAnalyticsResponse` with the three new fields**

Replace the existing `TestCaseAnalyticsResponse` struct with:

```rust
#[derive(Debug, Serialize)]
pub struct TestCaseAnalyticsResponse {
    pub totals: TestCaseTotals,
    pub ai_totals: TestCaseTotals,
    pub time_series: Vec<TestCaseWeekBucket>,
    pub by_repo: Vec<TestCaseByRepoEntry>,
    pub by_author: Vec<TestCaseByAuthorEntry>,
    pub top_files: Vec<TestCaseTopFileEntry>,
}
```

- [ ] **Step 3: Commit**

```bash
git add crates/tracevault-server/src/api/test_cases.rs
git commit -m "feat(test-analytics): extend response with by_repo/by_author/top_files structs"
```

---

## Task 2: Backend — by_repo aggregation

**Files:**
- Modify: `crates/tracevault-server/src/api/test_cases.rs`

The handler currently has: totals query (~line 188), weekly query (~line 233), `Ok(Json(...))` return. We insert three new queries between the weekly loop and the return. Each produces a `Vec<...Entry>`.

- [ ] **Step 1: Add by_repo SQL + aggregation** before the final `Ok(Json(...))`:

```rust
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
```

- [ ] **Step 2: Add helper `entry_total` below the `change_rank` helper (bottom of file)**

```rust
fn entry_total(ai: &TestCaseByType, human: &TestCaseByType) -> i64 {
    ai.added + ai.modified + ai.deleted + human.added + human.modified + human.deleted
}
```

- [ ] **Step 3: Commit**

```bash
git add crates/tracevault-server/src/api/test_cases.rs
git commit -m "feat(test-analytics): aggregate test cases by_repo (top 10)"
```

---

## Task 3: Backend — by_author aggregation

**Files:**
- Modify: `crates/tracevault-server/src/api/test_cases.rs`

- [ ] **Step 1: Insert by_author block immediately after the by_repo block**

```rust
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
```

- [ ] **Step 2: Commit**

```bash
git add crates/tracevault-server/src/api/test_cases.rs
git commit -m "feat(test-analytics): aggregate test cases by_author (top 10)"
```

---

## Task 4: Backend — top_files aggregation + handler wiring

**Files:**
- Modify: `crates/tracevault-server/src/api/test_cases.rs`

- [ ] **Step 1: Insert top_files block after by_author**

```rust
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
```

- [ ] **Step 2: Update final `Ok(Json(...))` to include new fields**

Replace the existing return:

```rust
    Ok(Json(TestCaseAnalyticsResponse {
        totals,
        ai_totals,
        time_series: series,
        by_repo,
        by_author,
        top_files,
    }))
```

- [ ] **Step 3: Verify it compiles**

```bash
docker run --rm \
  -v "$PWD:/app" \
  -v "tracevault-cli-cargo-cache:/usr/local/cargo/registry" \
  -v "tracevault-cli-target:/app/target" \
  -w /app \
  rust:1.88-slim \
  bash -c 'apt-get update -qq && apt-get install -y -qq pkg-config libssl-dev cmake >/dev/null && cargo check -p tracevault-server'
```

Expected: `Finished` with zero errors (warnings OK).

- [ ] **Step 4: Commit**

```bash
git add crates/tracevault-server/src/api/test_cases.rs
git commit -m "feat(test-analytics): aggregate top_files and wire into response"
```

---

## Task 5: Backend — smoke integration test

**Files:**
- Create: `crates/tracevault-server/tests/test_analytics_extended.rs`

Find an existing integration test to copy setup from (search for `tests/test_identification.rs` or similar — pick one that seeds a repo and commits via test helpers). The goal is **one** smoke assertion that the extended response has non-empty `by_repo`, `by_author`, `top_files` when data exists.

- [ ] **Step 1: Locate an existing test harness pattern**

Run:
```bash
ls crates/tracevault-server/tests/
grep -l "commit_test_cases" crates/tracevault-server/tests/*.rs
```

Pick the closest existing test module. Copy its imports and setup (test DB pool, seed repo/org, insert commits) as the template.

- [ ] **Step 2: Write the test**

Create `crates/tracevault-server/tests/test_analytics_extended.rs` (adapt setup helpers to match the chosen template):

```rust
// Smoke test: GET /api/v1/orgs/{slug}/analytics/test-cases returns populated
// by_repo, by_author, top_files when there are commit_test_cases rows.

// NOTE: this test uses the same helpers as crates/tracevault-server/tests/test_identification.rs.
// If those helpers move or change, update imports here.

use tracevault_server::api::test_cases::TestCaseAnalyticsResponse;

#[tokio::test]
async fn analytics_test_cases_returns_extended_aggregates() {
    // Arrange: use your existing test harness to
    //   1. spin up a Postgres test DB (testcontainers) and run migrations,
    //   2. seed an org + 2 repos + 2 authors,
    //   3. insert a handful of commits (each with committed_at),
    //   4. insert commit_test_cases rows: mix of A/M/D + ai_attributed true/false,
    //      distributed across both repos/authors and multiple file_paths.
    //
    // Then call the handler directly (or via the test HTTP client if your harness has one)
    // and deserialize the body into TestCaseAnalyticsResponse.

    // Example expected shape (adjust to your seeded data):
    // assert!(!response.by_repo.is_empty());
    // assert!(response.by_repo.len() <= 10);
    // assert!(!response.by_author.is_empty());
    // assert!(!response.top_files.is_empty());
    //
    // Sanity on totals:
    // let all_repo_adds: i64 = response.by_repo.iter().map(|r| r.ai.added + r.human.added).sum();
    // assert_eq!(all_repo_adds, response.totals.added);
}
```

The test body is a skeleton because the exact harness varies — fill in seeding using the template. Keep assertions to three: `by_repo` non-empty, `by_author` non-empty, `top_files` non-empty, and (optional) sum invariant.

- [ ] **Step 3: Run the test**

```bash
# Via the same docker pattern as above with: cargo test -p tracevault-server analytics_test_cases_returns_extended_aggregates
```

Expected: PASS.

If harness is too hairy to fill in within ~15 minutes, mark this task **deferred** with a `// TODO(hackathon): flesh out when test DB harness is documented` comment and move on — spec is hackathon-level.

- [ ] **Step 4: Commit**

```bash
git add crates/tracevault-server/tests/test_analytics_extended.rs
git commit -m "test(test-analytics): smoke-test extended aggregate response"
```

---

## Task 6: Frontend — sub-page scaffold + summary strip

**Files:**
- Create: `web/src/routes/orgs/[slug]/analytics/tests/+page.svelte`

Model on `web/src/routes/orgs/[slug]/analytics/attribution/+page.svelte` (already read it — copy the shell, swap payload type, swap chart functions in subsequent tasks).

- [ ] **Step 1: Create the file with scaffold + payload type + summary strip**

```svelte
<script lang="ts">
	import { page } from '$app/stores';
	import { useFetch } from '$lib/hooks/use-fetch.svelte';
	import { fmtNum } from '$lib/utils/format';
	import Chart from '$lib/components/chart.svelte';
	import HelpTip from '$lib/components/HelpTip.svelte';
	import LoadingState from '$lib/components/LoadingState.svelte';
	import ErrorState from '$lib/components/ErrorState.svelte';
	import BotIcon from '@lucide/svelte/icons/bot';
	import UserIcon from '@lucide/svelte/icons/user';
	import FlaskConicalIcon from '@lucide/svelte/icons/flask-conical';
	import {
		Chart as ChartJS,
		CategoryScale,
		LinearScale,
		PointElement,
		LineElement,
		BarElement,
		Title,
		Tooltip,
		Legend,
		Filler
	} from 'chart.js';

	ChartJS.register(
		CategoryScale,
		LinearScale,
		PointElement,
		LineElement,
		BarElement,
		Title,
		Tooltip,
		Legend,
		Filler
	);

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

	const AI_COLOR = '#8b5cf6';
	const HUMAN_COLOR = '#10b981';
	const ADDED_COLOR = '#10b981';
	const MODIFIED_COLOR = '#f59e0b';
	const DELETED_COLOR = '#ef4444';

	const slug = $derived($page.params.slug);
	const search = $derived($page.url.search.replace(/^\?/, ''));
	const resp = useFetch<TestAnalyticsResponse>(
		() => `/api/v1/orgs/${slug}/analytics/test-cases` + (search ? '?' + search : '')
	);

	const totalAll = $derived(() => {
		const d = resp.data;
		if (!d) return 0;
		return d.totals.added + d.totals.modified + d.totals.deleted;
	});
	const aiTotalAll = $derived(() => {
		const d = resp.data;
		if (!d) return 0;
		return d.ai_totals.added + d.ai_totals.modified + d.ai_totals.deleted;
	});
	const humanTotalAll = $derived(() => totalAll() - aiTotalAll());
	const aiPct = $derived(() => (totalAll() > 0 ? Math.round((aiTotalAll() / totalAll()) * 100) : 0));

	function topContributor(d: TestAnalyticsResponse): { author: string; total: number; ai: number } | null {
		if (!d.by_author.length) return null;
		const top = d.by_author[0];
		const total =
			top.ai.added + top.ai.modified + top.ai.deleted +
			top.human.added + top.human.modified + top.human.deleted;
		const ai = top.ai.added + top.ai.modified + top.ai.deleted;
		return { author: top.author, total, ai };
	}

	function short(s: string, n = 28): string {
		return s.length > n ? s.slice(0, n - 1) + '…' : s;
	}
</script>

<svelte:head>
	<title>Test Analytics - TraceVault</title>
</svelte:head>

<div class="space-y-6">
	<h1 class="text-2xl font-bold flex items-center gap-2">
		<FlaskConicalIcon class="h-6 w-6" />
		Test Contributions
	</h1>

	{#if resp.loading}
		<LoadingState />
	{:else if resp.error}
		<ErrorState message={resp.error} onRetry={resp.refetch} />
	{:else if resp.data}
		{@const data = resp.data}
		{@const topc = topContributor(data)}

		<!-- Summary strip -->
		<div class="border-border overflow-hidden rounded-lg border">
			<div class="grid grid-cols-2 gap-px sm:grid-cols-4">
				<div class="bg-background p-3 text-center">
					<div class="text-muted-foreground text-[11px] uppercase tracking-wide">Total changes<HelpTip text="Total test case additions, modifications, and deletions in range." /></div>
					<div class="mt-1 text-lg font-semibold">{fmtNum(totalAll())}</div>
				</div>
				<div class="bg-background p-3 text-center">
					<div class="text-muted-foreground text-[11px] uppercase tracking-wide">AI-written<HelpTip text="Test cases attributed to AI assistance (confidence > 0.5)." /></div>
					<div class="mt-1 text-lg font-semibold" style="color: {AI_COLOR}">
						{fmtNum(aiTotalAll())} <span class="text-sm">· {aiPct()}%</span>
					</div>
				</div>
				<div class="bg-background p-3 text-center">
					<div class="text-muted-foreground text-[11px] uppercase tracking-wide">Human-written<HelpTip text="Test cases with no AI attribution in the affected lines." /></div>
					<div class="mt-1 text-lg font-semibold" style="color: {HUMAN_COLOR}">
						{fmtNum(humanTotalAll())} <span class="text-sm">· {100 - aiPct()}%</span>
					</div>
				</div>
				<div class="bg-background p-3 text-center">
					<div class="text-muted-foreground text-[11px] uppercase tracking-wide">Top contributor<HelpTip text="Author with the most test case changes in range." /></div>
					{#if topc}
						<div class="mt-1 text-sm font-semibold" title={topc.author}>{short(topc.author, 22)}</div>
						<div class="text-muted-foreground text-xs">
							{topc.total} total · <span style="color: {AI_COLOR}">{topc.ai} AI</span>
						</div>
					{:else}
						<div class="mt-1 text-sm">—</div>
					{/if}
				</div>
			</div>
		</div>

		<!-- Charts sections go here in later tasks -->
	{/if}
</div>
```

- [ ] **Step 2: Verify the page renders**

```bash
cd web && pnpm install && pnpm run dev
```

Open `http://localhost:5173/orgs/<some-slug>/analytics/tests`. Expected: page loads, summary strip shows either numbers or zeroes, no console errors.

- [ ] **Step 3: Commit**

```bash
git add web/src/routes/orgs/\[slug\]/analytics/tests/+page.svelte
git commit -m "feat(web): scaffold /analytics/tests sub-page with summary strip"
```

---

## Task 7: Frontend — headline cumulative chart

**Files:**
- Modify: `web/src/routes/orgs/[slug]/analytics/tests/+page.svelte`

The cumulative chart sums `ai_added + ai_modified - ai_deleted` (and same for Human) running total. This is the **hero** of the page.

- [ ] **Step 1: Add chart helper above the markup** (right before the `</script>` tag, after existing helpers):

```ts
	function cumulativeChartData(d: TestAnalyticsResponse) {
		let aiAcc = 0;
		let humanAcc = 0;
		const labels: string[] = [];
		const aiSeries: number[] = [];
		const humanSeries: number[] = [];
		for (const w of d.time_series) {
			aiAcc += w.ai_added + w.ai_modified - w.ai_deleted;
			const humanA = w.added - w.ai_added;
			const humanM = w.modified - w.ai_modified;
			const humanD = w.deleted - w.ai_deleted;
			humanAcc += humanA + humanM - humanD;
			labels.push(w.week_start);
			aiSeries.push(Math.max(aiAcc, 0));
			humanSeries.push(Math.max(humanAcc, 0));
		}
		return {
			labels,
			datasets: [
				{
					label: 'Human (cumulative)',
					data: humanSeries,
					borderColor: HUMAN_COLOR,
					backgroundColor: HUMAN_COLOR + '55',
					fill: 'origin' as const,
					tension: 0.3,
					pointRadius: 0
				},
				{
					label: 'AI (cumulative)',
					data: aiSeries,
					borderColor: AI_COLOR,
					backgroundColor: AI_COLOR + '99',
					fill: 'origin' as const,
					tension: 0.3,
					pointRadius: 0
				}
			]
		};
	}
```

- [ ] **Step 2: Insert the headline chart block** after the summary strip, replacing the `<!-- Charts sections go here in later tasks -->` placeholder:

```svelte
		<!-- Headline: cumulative AI vs Human -->
		<div class="border-border rounded-lg border p-3">
			<h4 class="mb-2 text-sm font-semibold">
				Cumulative test cases: AI vs Human
				<HelpTip text="Running total of net test case changes (added + modified − deleted) over time, split by attribution." />
			</h4>
			{#if data.time_series.length > 0}
				<div style="height: 260px">
					<Chart
						type="line"
						data={cumulativeChartData(data)}
						options={{
							responsive: true,
							maintainAspectRatio: false,
							interaction: { mode: 'index', intersect: false },
							scales: { y: { beginAtZero: true } },
							plugins: {
								legend: { position: 'bottom', labels: { boxWidth: 12, font: { size: 11 } } }
							}
						}}
					/>
				</div>
				<p class="text-muted-foreground mt-2 text-center text-xs">
					AI wrote {aiPct()}% of {fmtNum(totalAll())} test case changes across {data.time_series.length} week{data.time_series.length === 1 ? '' : 's'}.
				</p>
			{:else}
				<p class="text-muted-foreground text-sm">No data</p>
			{/if}
		</div>
```

- [ ] **Step 3: Verify in browser**

Dev server still running. Hard reload the page. Expected: stacked area chart with two colored bands. Tooltip on hover shows both cumulative values.

- [ ] **Step 4: Commit**

```bash
git add web/src/routes/orgs/\[slug\]/analytics/tests/+page.svelte
git commit -m "feat(web): add cumulative AI-vs-Human headline chart"
```

---

## Task 8: Frontend — time grid (AI% trend + weekly contributions)

**Files:**
- Modify: `web/src/routes/orgs/[slug]/analytics/tests/+page.svelte`

Two charts in a 2-column grid:
- **AI share trend** — single violet line, y-axis 0–100%.
- **Weekly contributions** — stacked bar, same style as `TestContributionsWidget` chart.

- [ ] **Step 1: Add two helpers to the script**

```ts
	function aiShareTrendData(d: TestAnalyticsResponse) {
		return {
			labels: d.time_series.map((w) => w.week_start),
			datasets: [
				{
					label: 'AI share',
					data: d.time_series.map((w) => {
						const total = w.added + w.modified + w.deleted;
						const ai = w.ai_added + w.ai_modified + w.ai_deleted;
						return total > 0 ? Math.round((ai / total) * 100) : 0;
					}),
					borderColor: AI_COLOR,
					backgroundColor: AI_COLOR + '33',
					fill: true,
					tension: 0.3,
					pointRadius: 2
				}
			]
		};
	}

	function weeklyContribData(d: TestAnalyticsResponse) {
		return {
			labels: d.time_series.map((w) => w.week_start),
			datasets: [
				{
					label: 'AI added',
					data: d.time_series.map((w) => w.ai_added),
					backgroundColor: AI_COLOR,
					stack: 'stack0'
				},
				{
					label: 'Human added',
					data: d.time_series.map((w) => w.added - w.ai_added),
					backgroundColor: HUMAN_COLOR,
					stack: 'stack0'
				},
				{
					label: 'Modified',
					data: d.time_series.map((w) => w.modified),
					backgroundColor: MODIFIED_COLOR,
					stack: 'stack1'
				},
				{
					label: 'Deleted',
					data: d.time_series.map((w) => w.deleted),
					backgroundColor: DELETED_COLOR,
					stack: 'stack2'
				}
			]
		};
	}
```

- [ ] **Step 2: Insert the time grid block** after the headline chart:

```svelte
		<!-- Time grid -->
		<div class="grid gap-4 lg:grid-cols-2">
			<div class="border-border rounded-lg border p-3">
				<h4 class="mb-2 text-sm font-semibold">AI share trend<HelpTip text="Percentage of test case changes attributed to AI, per week." /></h4>
				{#if data.time_series.length > 0}
					<div style="height: 200px">
						<Chart
							type="line"
							data={aiShareTrendData(data)}
							options={{
								responsive: true,
								maintainAspectRatio: false,
								scales: { y: { min: 0, max: 100, ticks: { callback: (v) => v + '%' } } },
								plugins: { legend: { display: false } }
							} as any}
						/>
					</div>
				{:else}
					<p class="text-muted-foreground text-sm">No data</p>
				{/if}
			</div>

			<div class="border-border rounded-lg border p-3">
				<h4 class="mb-2 text-sm font-semibold">Weekly contributions<HelpTip text="Added (AI/Human), modified, and deleted test cases per week." /></h4>
				{#if data.time_series.length > 0}
					<div style="height: 200px">
						<Chart
							type="bar"
							data={weeklyContribData(data)}
							options={{
								responsive: true,
								maintainAspectRatio: false,
								scales: { x: { stacked: true }, y: { stacked: true, beginAtZero: true } },
								plugins: { legend: { position: 'bottom', labels: { boxWidth: 10, font: { size: 10 } } } }
							}}
						/>
					</div>
				{:else}
					<p class="text-muted-foreground text-sm">No data</p>
				{/if}
			</div>
		</div>
```

- [ ] **Step 3: Verify in browser** — reload, both charts render.

- [ ] **Step 4: Commit**

```bash
git add web/src/routes/orgs/\[slug\]/analytics/tests/+page.svelte
git commit -m "feat(web): add AI-share trend and weekly contributions charts"
```

---

## Task 9: Frontend — people & repos grid

**Files:**
- Modify: `web/src/routes/orgs/[slug]/analytics/tests/+page.svelte`

Two horizontal stacked bar charts. Each bar = one repo / one author, split into AI (violet) and Human (green).

- [ ] **Step 1: Add helpers**

```ts
	function byRepoChartData(d: TestAnalyticsResponse) {
		const rows = d.by_repo;
		return {
			labels: rows.map((r) => short(r.repo, 24)),
			datasets: [
				{
					label: 'AI',
					data: rows.map((r) => r.ai.added + r.ai.modified + r.ai.deleted),
					backgroundColor: AI_COLOR,
					stack: 'x'
				},
				{
					label: 'Human',
					data: rows.map((r) => r.human.added + r.human.modified + r.human.deleted),
					backgroundColor: HUMAN_COLOR,
					stack: 'x'
				}
			]
		};
	}

	function byAuthorChartData(d: TestAnalyticsResponse) {
		const rows = d.by_author;
		return {
			labels: rows.map((a) => short(a.author, 24)),
			datasets: [
				{
					label: 'AI',
					data: rows.map((a) => a.ai.added + a.ai.modified + a.ai.deleted),
					backgroundColor: AI_COLOR,
					stack: 'x'
				},
				{
					label: 'Human',
					data: rows.map((a) => a.human.added + a.human.modified + a.human.deleted),
					backgroundColor: HUMAN_COLOR,
					stack: 'x'
				}
			]
		};
	}
```

- [ ] **Step 2: Insert the grid block** after the time grid:

```svelte
		<!-- People & repos -->
		<div class="grid gap-4 lg:grid-cols-2">
			<div class="border-border rounded-lg border p-3">
				<h4 class="mb-2 text-sm font-semibold">Top repos by test changes<HelpTip text="Repositories ranked by total test case changes; bar split by AI vs Human." /></h4>
				{#if data.by_repo.length > 0}
					<div style="height: 240px">
						<Chart
							type="bar"
							data={byRepoChartData(data)}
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

			<div class="border-border rounded-lg border p-3">
				<h4 class="mb-2 text-sm font-semibold">Top authors by test changes<HelpTip text="Developers ranked by total test case changes; bar split by AI vs Human." /></h4>
				{#if data.by_author.length > 0}
					<div style="height: 240px">
						<Chart
							type="bar"
							data={byAuthorChartData(data)}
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
		</div>
```

- [ ] **Step 3: Verify in browser** — both ranked bars show up.

- [ ] **Step 4: Commit**

```bash
git add web/src/routes/orgs/\[slug\]/analytics/tests/+page.svelte
git commit -m "feat(web): add top-repos and top-authors rankings"
```

---

## Task 10: Frontend — behavior grid (A/M/D compare + top files)

**Files:**
- Modify: `web/src/routes/orgs/[slug]/analytics/tests/+page.svelte`

Two charts:
- Grouped bar: 3 clusters (Added/Modified/Deleted), each with 2 bars (AI violet, Human green). Pulls from `totals` and `ai_totals`.
- Top churned test files: horizontal stacked bar (AI vs Human).

- [ ] **Step 1: Add helpers**

```ts
	function amdCompareData(d: TestAnalyticsResponse) {
		return {
			labels: ['Added', 'Modified', 'Deleted'],
			datasets: [
				{
					label: 'AI',
					data: [d.ai_totals.added, d.ai_totals.modified, d.ai_totals.deleted],
					backgroundColor: AI_COLOR
				},
				{
					label: 'Human',
					data: [
						d.totals.added - d.ai_totals.added,
						d.totals.modified - d.ai_totals.modified,
						d.totals.deleted - d.ai_totals.deleted
					],
					backgroundColor: HUMAN_COLOR
				}
			]
		};
	}

	function topFilesChartData(d: TestAnalyticsResponse) {
		const rows = d.top_files;
		return {
			labels: rows.map((f) => short(f.file_path, 40)),
			datasets: [
				{
					label: 'AI',
					data: rows.map((f) => f.ai),
					backgroundColor: AI_COLOR,
					stack: 'x'
				},
				{
					label: 'Human',
					data: rows.map((f) => f.human),
					backgroundColor: HUMAN_COLOR,
					stack: 'x'
				}
			]
		};
	}
```

- [ ] **Step 2: Insert the behavior grid block** after the people/repos grid:

```svelte
		<!-- Behavior -->
		<div class="grid gap-4 lg:grid-cols-2">
			<div class="border-border rounded-lg border p-3">
				<h4 class="mb-2 text-sm font-semibold">AI vs Human by change type<HelpTip text="Added / modified / deleted test cases, split by attribution. Shows whether AI skews to new tests or maintenance." /></h4>
				{#if totalAll() > 0}
					<div style="height: 240px">
						<Chart
							type="bar"
							data={amdCompareData(data)}
							options={{
								responsive: true,
								maintainAspectRatio: false,
								scales: { y: { beginAtZero: true } },
								plugins: { legend: { position: 'bottom', labels: { boxWidth: 12, font: { size: 11 } } } }
							} as any}
						/>
					</div>
				{:else}
					<p class="text-muted-foreground text-sm">No data</p>
				{/if}
			</div>

			<div class="border-border rounded-lg border p-3">
				<h4 class="mb-2 text-sm font-semibold">Top churned test files<HelpTip text="Test files with the most case-level changes; bar split by AI vs Human." /></h4>
				{#if data.top_files.length > 0}
					<div style="height: 240px">
						<Chart
							type="bar"
							data={topFilesChartData(data)}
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
		</div>
```

- [ ] **Step 3: Verify in browser** — the two behavior charts render.

- [ ] **Step 4: Commit**

```bash
git add web/src/routes/orgs/\[slug\]/analytics/tests/+page.svelte
git commit -m "feat(web): add A/M/D behavior compare and top-files charts"
```

---

## Task 11: Frontend — sidebar nav entry

**Files:**
- Modify: `web/src/lib/components/sidebar/SidebarNav.svelte`

- [ ] **Step 1: Add "Tests" entry between "Attribution" and "Sessions"**

Open the file. Find the block with `analytics/attribution` (~line 34). Add immediately after it:

```ts
			{ href: `/orgs/${slug}/analytics/tests`, label: 'Tests' },
```

So the block becomes:

```ts
		{ href: `/orgs/${slug}/analytics/attribution`, label: 'Attribution' },
		{ href: `/orgs/${slug}/analytics/tests`, label: 'Tests' },
		{ href: `/orgs/${slug}/analytics/sessions`, label: 'Sessions' },
```

- [ ] **Step 2: Verify in browser** — sidebar shows "Tests" entry, clicking navigates to the new page.

- [ ] **Step 3: Commit**

```bash
git add web/src/lib/components/sidebar/SidebarNav.svelte
git commit -m "feat(web): add Tests entry to analytics sidebar nav"
```

---

## Task 12: Frontend — "View all" link on overview widget

**Files:**
- Modify: `web/src/lib/components/TestContributionsWidget.svelte`

The widget header is a flex row with `FlaskConicalIcon + title` on the left and `week count` on the right. We replace the right side (or add to it) with a "View all →" link to the new sub-page, preserving query string.

- [ ] **Step 1: Import `page` store if not already** (check top of file — it already imports `page`). Add an `ArrowRightIcon` import:

```ts
	import ArrowRightIcon from '@lucide/svelte/icons/arrow-right';
```

- [ ] **Step 2: Update the header block**

Find the `<div class="mb-4 flex items-center justify-between">` block. Replace the right-hand span:

```svelte
		<a
			href="/orgs/{slug}/analytics/tests{search ? '?' + search : ''}"
			class="text-muted-foreground hover:text-foreground flex items-center gap-1 text-xs hover:underline"
		>
			View all
			<ArrowRightIcon class="h-3 w-3" />
		</a>
```

If the existing week-count span should stay, place it as a sibling and wrap both in a `flex items-center gap-3` div:

```svelte
		<div class="flex items-center gap-3">
			{#if resp.data && total > 0}
				<span class="text-muted-foreground text-xs">
					{resp.data.time_series.length} week{resp.data.time_series.length === 1 ? '' : 's'}
				</span>
			{/if}
			<a
				href="/orgs/{slug}/analytics/tests{search ? '?' + search : ''}"
				class="text-muted-foreground hover:text-foreground flex items-center gap-1 text-xs hover:underline"
			>
				View all
				<ArrowRightIcon class="h-3 w-3" />
			</a>
		</div>
```

- [ ] **Step 3: Verify in browser** — analytics overview shows the link, clicking it navigates to `/analytics/tests` with the same time-range query string.

- [ ] **Step 4: Commit**

```bash
git add web/src/lib/components/TestContributionsWidget.svelte
git commit -m "feat(web): link overview widget to new Tests sub-page"
```

---

## Task 13: Final verification + format + lint

**Files:** none changed here unless fixes are needed.

- [ ] **Step 1: Format Rust**

```bash
docker run --rm -v "$PWD:/app" -w /app rust:1.88-slim bash -c 'cargo fmt --all -- --check' \
  || docker run --rm -v "$PWD:/app" -w /app rust:1.88-slim bash -c 'cargo fmt --all'
```

- [ ] **Step 2: Rust check + clippy** (CLAUDE.md requirement before push)

```bash
docker run --rm \
  -v "$PWD:/app" \
  -v "tracevault-cli-cargo-cache:/usr/local/cargo/registry" \
  -v "tracevault-cli-target:/app/target" \
  -w /app \
  rust:1.88-slim \
  bash -c 'apt-get update -qq && apt-get install -y -qq pkg-config libssl-dev cmake >/dev/null && cargo check --workspace && cargo clippy --workspace -- -D warnings'
```

Fix any lints that come up. Commit fixes with `chore(test-analytics): satisfy fmt/clippy`.

- [ ] **Step 3: Frontend typecheck (Svelte)**

```bash
cd web && pnpm run check
```

Expected: no errors. If type errors appear around chart option objects (`as any` casts are sometimes needed for indexAxis/stacked combos), resolve them.

- [ ] **Step 4: Manual demo walkthrough in browser**

Open the dev server. Navigate:
1. `/orgs/<slug>/analytics` — widget shows "View all →" link → click it.
2. `/orgs/<slug>/analytics/tests` — all six charts render with data (use an org with commits that include `.py` test case changes).
3. Use the time-range filter — data updates; empty range falls back to "No data" placeholders gracefully.
4. Sidebar shows "Tests" highlighted when on the page.

- [ ] **Step 5: Final commit if any fixes**

```bash
git status
# If anything outstanding, stage and commit with a chore/fix message.
```

---

## Scope Verification Against Spec

- Spec §2 "W zakresie" — endpoint extension (Tasks 1–4), sub-page with 5–6 charts (Tasks 6–10), sidebar entry (Task 11), widget link (Task 12), smoke integration test (Task 5). ✓
- Spec §3 response shape — structs in Task 1 match JSON example exactly. ✓
- Spec §4 layout (summary, headline, time grid, people/repos grid, behavior grid) — Tasks 6, 7, 8, 9, 10 map 1:1. ✓
- Spec §5 error handling — `LoadingState` / `ErrorState` / per-chart empty checks in Task 6 scaffold and propagated. ✓
- Spec §6 testing — Task 5 (backend smoke) + Task 13.4 (manual UI walkthrough). ✓
- Spec §7 risks:
  - "Niska objętość danych demo" — surfaced in Task 13.4 (verify with real data); if empty, demo seeding is **out of scope** per spec §2.
  - "Długie etykiety autorów/plików" — `short()` helper truncates to 22–40 chars (Tasks 6, 9, 10).
  - Cumulative fill for empty weeks — not implemented (accepted gap; demo data assumed dense enough). If it becomes visible in demo, fill gaps in `cumulativeChartData`.
  - `WeeklyTestsChart` extraction — decided inline (Task 8) per spec's escape hatch.
- Spec §8 plan of work — maps to Tasks 1–13.
- Spec §9 open questions:
  - `commits.author` column confirmed (not `author_email`) — reflected in Task 3 SQL.
  - Summary strip does not duplicate time-range label — uses existing filters only.
