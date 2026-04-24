<script lang="ts">
	import { page } from '$app/stores';
	import { useFetch } from '$lib/hooks/use-fetch.svelte';
	import Chart from '$lib/components/chart.svelte';
	import ArrowRightIcon from '@lucide/svelte/icons/arrow-right';
	import BotIcon from '@lucide/svelte/icons/bot';
	import FlaskConicalIcon from '@lucide/svelte/icons/flask-conical';
	import UserIcon from '@lucide/svelte/icons/user';

	interface Totals {
		added: number;
		modified: number;
		deleted: number;
	}
	interface WeekBucket {
		week_start: string;
		added: number;
		modified: number;
		deleted: number;
		ai_added: number;
		ai_modified: number;
		ai_deleted: number;
	}
	interface Response {
		totals: Totals;
		ai_totals: Totals;
		time_series: WeekBucket[];
	}

	const slug = $derived($page.params.slug);
	const search = $derived($page.url.search.replace(/^\?/, ''));

	const resp = useFetch<Response>(
		() => `/api/v1/orgs/${slug}/analytics/test-cases` + (search ? '?' + search : '')
	);

	const total = $derived(
		(resp.data?.totals.added ?? 0) +
			(resp.data?.totals.modified ?? 0) +
			(resp.data?.totals.deleted ?? 0)
	);
	const aiTotal = $derived(
		(resp.data?.ai_totals.added ?? 0) +
			(resp.data?.ai_totals.modified ?? 0) +
			(resp.data?.ai_totals.deleted ?? 0)
	);
	const humanTotal = $derived(total - aiTotal);
	const aiPct = $derived(total > 0 ? Math.round((aiTotal / total) * 100) : 0);

	function chartData(d: Response) {
		return {
			labels: d.time_series.map((p) => p.week_start),
			datasets: [
				{
					label: 'AI added',
					data: d.time_series.map((p) => p.ai_added),
					backgroundColor: '#8b5cf6',
					stack: 'stack0'
				},
				{
					label: 'Human added',
					data: d.time_series.map((p) => p.added - p.ai_added),
					backgroundColor: 'rgba(16,185,129,0.8)',
					stack: 'stack0'
				},
				{
					label: 'AI modified',
					data: d.time_series.map((p) => p.ai_modified),
					backgroundColor: 'rgba(139,92,246,0.55)',
					stack: 'stack1'
				},
				{
					label: 'Human modified',
					data: d.time_series.map((p) => p.modified - p.ai_modified),
					backgroundColor: 'rgba(245,158,11,0.8)',
					stack: 'stack1'
				},
				{
					label: 'Deleted',
					data: d.time_series.map((p) => p.deleted),
					backgroundColor: 'rgba(239,68,68,0.7)',
					stack: 'stack2'
				}
			]
		};
	}

	const chartOptions = {
		responsive: true,
		maintainAspectRatio: false,
		scales: {
			x: { stacked: true, ticks: { font: { size: 10 } } },
			y: { stacked: true, beginAtZero: true, ticks: { font: { size: 10 } } }
		},
		plugins: {
			legend: { position: 'bottom', labels: { boxWidth: 10, font: { size: 10 } } },
			tooltip: { mode: 'index', intersect: false }
		}
	} as const;
</script>

<div class="border-border rounded-lg border p-4">
	<div class="mb-4 flex items-center justify-between">
		<h3 class="flex items-center gap-2 text-sm font-semibold">
			<FlaskConicalIcon class="h-4 w-4" />
			Test contributions
		</h3>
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
	</div>

	{#if resp.loading}
		<p class="text-muted-foreground py-10 text-center text-sm">Loading…</p>
	{:else if resp.error}
		<p class="text-destructive text-xs">{resp.error}</p>
	{:else if resp.data && total > 0}
		<!-- Summary row -->
		<div class="mb-4 grid gap-3 sm:grid-cols-3">
			<div
				class="border-border rounded-md border p-3"
				style="background: color-mix(in oklch, #8b5cf6 6%, transparent)"
			>
				<div class="text-muted-foreground flex items-center gap-1.5 text-[10px] font-semibold uppercase tracking-wider">
					<BotIcon class="h-3 w-3" /> AI-written
				</div>
				<div class="mt-1 flex items-baseline gap-2">
					<span class="text-2xl font-bold" style="color: #8b5cf6">{aiTotal}</span>
					<span class="text-muted-foreground text-xs">/ {total}</span>
					<span class="ml-auto text-sm font-semibold" style="color: #8b5cf6">{aiPct}%</span>
				</div>
				<div class="bg-muted mt-2 h-1.5 w-full overflow-hidden rounded-full">
					<div class="h-full" style="width: {aiPct}%; background: #8b5cf6"></div>
				</div>
			</div>

			<div
				class="border-border rounded-md border p-3"
				style="background: color-mix(in oklch, #10b981 6%, transparent)"
			>
				<div class="text-muted-foreground flex items-center gap-1.5 text-[10px] font-semibold uppercase tracking-wider">
					<UserIcon class="h-3 w-3" /> Human-written
				</div>
				<div class="mt-1 flex items-baseline gap-2">
					<span class="text-2xl font-bold" style="color: #10b981">{humanTotal}</span>
					<span class="text-muted-foreground text-xs">/ {total}</span>
					<span class="ml-auto text-sm font-semibold" style="color: #10b981"
						>{100 - aiPct}%</span
					>
				</div>
				<div class="bg-muted mt-2 h-1.5 w-full overflow-hidden rounded-full">
					<div class="h-full" style="width: {100 - aiPct}%; background: #10b981"></div>
				</div>
			</div>

			<div class="border-border rounded-md border p-3">
				<div class="text-muted-foreground text-[10px] font-semibold uppercase tracking-wider">
					Breakdown
				</div>
				<div class="mt-1 space-y-0.5 text-xs">
					<div class="flex items-center justify-between">
						<span class="text-muted-foreground">Added</span>
						<span class="font-mono font-semibold" style="color: #10b981">
							+{resp.data.totals.added}
						</span>
					</div>
					<div class="flex items-center justify-between">
						<span class="text-muted-foreground">Modified</span>
						<span class="font-mono font-semibold" style="color: #f59e0b">
							~{resp.data.totals.modified}
						</span>
					</div>
					<div class="flex items-center justify-between">
						<span class="text-muted-foreground">Deleted</span>
						<span class="font-mono font-semibold" style="color: #ef4444">
							−{resp.data.totals.deleted}
						</span>
					</div>
				</div>
			</div>
		</div>

		<!-- Stacked weekly chart -->
		<div style="height: 220px">
			<Chart type="bar" data={chartData(resp.data)} options={chartOptions as any} />
		</div>
	{:else}
		<div class="text-muted-foreground flex flex-col items-center gap-2 py-10 text-center text-sm">
			<FlaskConicalIcon class="h-6 w-6 opacity-50" />
			<p>No Python test changes in this range.</p>
			<p class="text-xs">Push a commit that touches a <code class="font-mono">.py</code> test file to see data here.</p>
		</div>
	{/if}
</div>
