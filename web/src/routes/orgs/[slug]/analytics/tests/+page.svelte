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
	{/if}
</div>
