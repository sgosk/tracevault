<script lang="ts">
	import { page } from '$app/stores';
	import { useFetch } from '$lib/hooks/use-fetch.svelte';
	import { fmtNum } from '$lib/utils/format';
	import Chart from '$lib/components/chart.svelte';
	import HelpTip from '$lib/components/HelpTip.svelte';
	import LoadingState from '$lib/components/LoadingState.svelte';
	import ErrorState from '$lib/components/ErrorState.svelte';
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

	const slug = $derived($page.params.slug);
	const search = $derived($page.url.search.replace(/^\?/, ''));
	const resp = useFetch<TestAnalyticsResponse>(
		() => `/api/v1/orgs/${slug}/analytics/test-cases` + (search ? '?' + search : '')
	);

	const totalAll = $derived(
		resp.data
			? resp.data.totals.added + resp.data.totals.modified + resp.data.totals.deleted
			: 0
	);
	const aiTotalAll = $derived(
		resp.data
			? resp.data.ai_totals.added + resp.data.ai_totals.modified + resp.data.ai_totals.deleted
			: 0
	);
	const humanTotalAll = $derived(totalAll - aiTotalAll);
	const aiPct = $derived(totalAll > 0 ? Math.round((aiTotalAll / totalAll) * 100) : 0);

	function short(s: string, n = 28): string {
		return s.length > n ? s.slice(0, n - 1) + '…' : s;
	}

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

	function cumulativeChartData(d: TestAnalyticsResponse) {
		// Net test cases in existence: added creates one, deleted removes one, modified
		// is a touch on an existing case and doesn't change the count.
		let aiAcc = 0;
		let humanAcc = 0;
		const labels: string[] = [];
		const aiSeries: number[] = [];
		const humanSeries: number[] = [];
		for (const w of d.time_series) {
			aiAcc += w.ai_added - w.ai_deleted;
			const humanA = w.added - w.ai_added;
			const humanD = w.deleted - w.ai_deleted;
			humanAcc += humanA - humanD;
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
</script>

<svelte:head>
	<title>Test Analytics - TraceVault</title>
</svelte:head>

<div class="space-y-6">
	<h1 class="flex items-center gap-2 text-2xl font-bold">
		<FlaskConicalIcon class="h-6 w-6" />
		Test Contributions
	</h1>

	{#if resp.loading}
		<LoadingState />
	{:else if resp.error}
		<ErrorState message={resp.error} onRetry={resp.refetch} />
	{:else if resp.data}
		{@const data = resp.data}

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

		<!-- Headline: cumulative AI vs Human -->
		<div class="border-border rounded-lg border p-3">
			<h4 class="mb-2 text-sm font-semibold">
				Cumulative test cases: AI vs Human
				<HelpTip text="Running net count of test cases over time (added − deleted per week), split by attribution." />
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
							plugins: { legend: { position: 'bottom', labels: { boxWidth: 12, font: { size: 11 } } } }
						} as any}
					/>
				</div>
				<p class="text-muted-foreground mt-2 text-center text-xs">
					AI wrote {aiPct}% of {fmtNum(totalAll)} test case changes across {data.time_series.length} week{data.time_series.length === 1 ? '' : 's'}.
				</p>
			{:else}
				<p class="text-muted-foreground text-sm">No data</p>
			{/if}
		</div>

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
	{/if}
</div>
