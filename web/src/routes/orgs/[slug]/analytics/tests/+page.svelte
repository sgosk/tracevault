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
	const MODIFIED_COLOR = '#f59e0b';
	const DELETED_COLOR = '#ef4444';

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
		{@const topc = topContributor(data)}

		<!-- Summary strip -->
		<div class="border-border overflow-hidden rounded-lg border">
			<div class="grid grid-cols-2 gap-px sm:grid-cols-4">
				<div class="bg-background p-3 text-center">
					<div class="text-muted-foreground text-[11px] uppercase tracking-wide">Total changes<HelpTip text="Total test case additions, modifications, and deletions in range." /></div>
					<div class="mt-1 text-lg font-semibold">{fmtNum(totalAll)}</div>
				</div>
				<div class="bg-background p-3 text-center">
					<div class="text-muted-foreground text-[11px] uppercase tracking-wide">AI-written<HelpTip text="Test cases attributed to AI assistance (confidence > 0.5)." /></div>
					<div class="mt-1 text-lg font-semibold" style="color: {AI_COLOR}">
						{fmtNum(aiTotalAll)} <span class="text-sm">· {aiPct}%</span>
					</div>
				</div>
				<div class="bg-background p-3 text-center">
					<div class="text-muted-foreground text-[11px] uppercase tracking-wide">Human-written<HelpTip text="Test cases with no AI attribution in the affected lines." /></div>
					<div class="mt-1 text-lg font-semibold" style="color: {HUMAN_COLOR}">
						{fmtNum(humanTotalAll)} <span class="text-sm">· {100 - aiPct}%</span>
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
								scales: { y: { min: 0, max: 100, ticks: { callback: (v: any) => v + '%' } } },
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
							} as any}
						/>
					</div>
				{:else}
					<p class="text-muted-foreground text-sm">No data</p>
				{/if}
			</div>
		</div>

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

		<!-- Behavior -->
		<div class="grid gap-4 lg:grid-cols-2">
			<div class="border-border rounded-lg border p-3">
				<h4 class="mb-2 text-sm font-semibold">AI vs Human by change type<HelpTip text="Added / modified / deleted test cases, split by attribution." /></h4>
				{#if totalAll > 0}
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
	{/if}
</div>
