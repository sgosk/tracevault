<script lang="ts">
	import { onDestroy } from 'svelte';
	import { useFetch } from '$lib/hooks/use-fetch.svelte';
	import BotIcon from '@lucide/svelte/icons/bot';
	import FlaskConicalIcon from '@lucide/svelte/icons/flask-conical';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import MinusIcon from '@lucide/svelte/icons/minus';

	type TestClass = 'unit' | 'integration' | 'e2e' | 'other' | 'unknown';

	interface TestCase {
		file_path: string;
		suite: string | null;
		name: string;
		change_type: 'A' | 'M' | 'D' | string;
		start_line: number;
		end_line: number;
		ai_attributed: boolean;
		class: TestClass | null;
		reasoning: string | null;
		status: 'pending' | 'classified' | 'failed' | null;
	}

	interface TestCaseSummaryByType {
		added: number;
		modified: number;
		deleted: number;
	}

	interface TestCaseSummary {
		added: number;
		modified: number;
		deleted: number;
		ai_attributed: TestCaseSummaryByType;
	}

	interface ClassifierInfo {
		model: string;
		prompt_version: string;
	}

	interface TestCasesResponse {
		summary: TestCaseSummary;
		cases: TestCase[];
		engine_version: string;
		classifier: ClassifierInfo | null;
		classification_pending: boolean;
	}

	interface Props {
		slug: string;
		commitId: string;
		commitSha: string;
		repoId: string;
	}

	let { slug, commitId, commitSha, repoId }: Props = $props();

	const resp = useFetch<TestCasesResponse>(
		() => `/api/v1/orgs/${slug}/traces/commits/${commitId}/test-cases`
	);

	// Poll every 3s while any row is still pending. Stops automatically once
	// every A/M case has a final class. Hard cap of ~2 minutes of polling.
	let pollTimer: ReturnType<typeof setInterval> | null = null;
	let pollTicks = 0;
	const MAX_POLL_TICKS = 40;

	$effect(() => {
		const pending = resp.data?.classification_pending ?? false;
		if (pending && !pollTimer) {
			pollTicks = 0;
			pollTimer = setInterval(() => {
				pollTicks++;
				if (pollTicks > MAX_POLL_TICKS) {
					stopPoll();
					return;
				}
				resp.refetch();
			}, 3000);
		} else if (!pending && pollTimer) {
			stopPoll();
		}
	});

	function stopPoll() {
		if (pollTimer) {
			clearInterval(pollTimer);
			pollTimer = null;
		}
	}

	onDestroy(stopPoll);

	const total = $derived(
		(resp.data?.summary.added ?? 0) +
			(resp.data?.summary.modified ?? 0) +
			(resp.data?.summary.deleted ?? 0)
	);

	const aiTotal = $derived(
		(resp.data?.summary.ai_attributed.added ?? 0) +
			(resp.data?.summary.ai_attributed.modified ?? 0) +
			(resp.data?.summary.ai_attributed.deleted ?? 0)
	);

	const aiPct = $derived(total > 0 ? Math.round((aiTotal / total) * 100) : 0);

	// Per-class counts across all A/M cases (deleted cases aren't classified).
	const classBreakdown = $derived.by(() => {
		const out: Record<TestClass, number> = {
			unit: 0,
			integration: 0,
			e2e: 0,
			other: 0,
			unknown: 0
		};
		for (const c of resp.data?.cases ?? []) {
			if (c.change_type === 'D') continue;
			const cls = (c.class ?? 'unknown') as TestClass;
			out[cls] = (out[cls] ?? 0) + 1;
		}
		return out;
	});

	const CLASS_STYLES: Record<TestClass, { color: string; label: string }> = {
		unit: { color: '#3b82f6', label: 'unit' },
		integration: { color: '#14b8a6', label: 'integration' },
		e2e: { color: '#ec4899', label: 'e2e' },
		other: { color: '#6b7280', label: 'other' },
		unknown: { color: '#9ca3af', label: 'unknown' }
	};

	function classStyle(cls: TestClass | null | undefined, status: string | null | undefined) {
		if (!cls || status === 'pending' || status === null) {
			return null;
		}
		return CLASS_STYLES[cls] ?? CLASS_STYLES.unknown;
	}

	function changeLabel(t: string) {
		if (t === 'A') return 'added';
		if (t === 'M') return 'modified';
		if (t === 'D') return 'deleted';
		return t;
	}

	function codeHref(c: TestCase) {
		return `/orgs/${slug}/repos/${repoId}/code/${encodeURIComponent(c.file_path)}?ref=${commitSha}&line=${c.start_line}`;
	}

	function chipTooltip(c: TestCase): string {
		if (c.status === 'failed') return 'Classification failed';
		if (c.status === 'pending' || c.status === null) return 'Classifying…';
		return c.reasoning ?? 'No reasoning recorded';
	}
</script>

{#if resp.loading}
	<!-- silent while first loading; the page-level spinner already ran -->
{:else if resp.error}
	<div class="border-border rounded-lg border">
		<h2
			class="text-muted-foreground border-border flex items-center gap-2 border-b px-3 pt-3 pb-2 text-sm font-semibold uppercase tracking-wide"
		>
			<FlaskConicalIcon class="h-3.5 w-3.5" />
			Test changes
		</h2>
		<p class="text-destructive px-3 py-3 text-xs">{resp.error}</p>
	</div>
{:else if resp.data && total > 0}
	<div class="border-border overflow-hidden rounded-lg border">
		<!-- Header with colorful summary -->
		<div class="border-border bg-muted/30 border-b px-4 py-3">
			<div class="flex items-center justify-between gap-4">
				<h2
					class="text-muted-foreground flex items-center gap-2 text-sm font-semibold uppercase tracking-wide"
				>
					<FlaskConicalIcon class="h-3.5 w-3.5" />
					Test changes
				</h2>
				<div class="flex items-center gap-3 text-xs">
					<!-- Added -->
					<div class="flex items-center gap-1.5">
						<span
							class="inline-flex h-5 w-5 items-center justify-center rounded"
							style="background: color-mix(in oklch, #10b981 18%, transparent); color: #10b981"
						>
							<PlusIcon class="h-3 w-3" />
						</span>
						<span class="font-semibold text-base" style="color: #10b981"
							>{resp.data.summary.added}</span
						>
						{#if resp.data.summary.ai_attributed.added > 0}
							<span
								class="inline-flex items-center gap-0.5 rounded-full px-1.5 py-0.5 text-[10px] font-medium"
								style="background: color-mix(in oklch, #8b5cf6 15%, transparent); color: #8b5cf6"
							>
								<BotIcon class="h-2.5 w-2.5" />
								{resp.data.summary.ai_attributed.added}
							</span>
						{/if}
					</div>
					<span class="text-muted-foreground">·</span>
					<!-- Modified -->
					<div class="flex items-center gap-1.5">
						<span
							class="inline-flex h-5 w-5 items-center justify-center rounded"
							style="background: color-mix(in oklch, #f59e0b 18%, transparent); color: #f59e0b"
						>
							<PencilIcon class="h-3 w-3" />
						</span>
						<span class="font-semibold text-base" style="color: #f59e0b"
							>{resp.data.summary.modified}</span
						>
						{#if resp.data.summary.ai_attributed.modified > 0}
							<span
								class="inline-flex items-center gap-0.5 rounded-full px-1.5 py-0.5 text-[10px] font-medium"
								style="background: color-mix(in oklch, #8b5cf6 15%, transparent); color: #8b5cf6"
							>
								<BotIcon class="h-2.5 w-2.5" />
								{resp.data.summary.ai_attributed.modified}
							</span>
						{/if}
					</div>
					<span class="text-muted-foreground">·</span>
					<!-- Deleted -->
					<div class="flex items-center gap-1.5">
						<span
							class="inline-flex h-5 w-5 items-center justify-center rounded"
							style="background: color-mix(in oklch, #ef4444 18%, transparent); color: #ef4444"
						>
							<MinusIcon class="h-3 w-3" />
						</span>
						<span class="font-semibold text-base" style="color: #ef4444"
							>{resp.data.summary.deleted}</span
						>
						{#if resp.data.summary.ai_attributed.deleted > 0}
							<span
								class="inline-flex items-center gap-0.5 rounded-full px-1.5 py-0.5 text-[10px] font-medium"
								style="background: color-mix(in oklch, #8b5cf6 15%, transparent); color: #8b5cf6"
							>
								<BotIcon class="h-2.5 w-2.5" />
								{resp.data.summary.ai_attributed.deleted}
							</span>
						{/if}
					</div>
				</div>
			</div>

			<!-- Class breakdown + AI line -->
			<div class="mt-2 flex items-center justify-between gap-3 text-xs">
				<span class="flex items-center gap-2 flex-wrap">
					{#each (['unit', 'integration', 'e2e', 'other', 'unknown'] as TestClass[]).filter((k) => classBreakdown[k] > 0) as cls}
						<span class="flex items-center gap-1">
							<span
								class="inline-block h-2 w-2 rounded-full"
								style="background: {CLASS_STYLES[cls].color}"
							></span>
							<span class="text-muted-foreground">
								<span class="font-semibold" style="color: {CLASS_STYLES[cls].color}"
									>{classBreakdown[cls]}</span
								>
								{CLASS_STYLES[cls].label}
							</span>
						</span>
					{/each}
					{#if resp.data.classification_pending}
						<span
							class="text-muted-foreground inline-flex items-center gap-1 italic animate-pulse"
						>
							classifying…
						</span>
					{/if}
				</span>
				<span class="flex items-center gap-1.5">
					<BotIcon class="h-3 w-3" style="color: #8b5cf6" />
					<span class="text-muted-foreground">
						<span class="font-semibold" style="color: #8b5cf6">{aiTotal}</span>
						by AI ({aiPct}%)
					</span>
				</span>
			</div>
		</div>

		<!-- Case list -->
		<ul class="divide-border divide-y">
			{#each resp.data.cases as c}
				<li>
					<a
						href={codeHref(c)}
						class="hover:bg-muted/40 flex items-center gap-3 px-4 py-2 text-xs transition-colors"
						title="Open in code browser"
					>
						<!-- change type glyph -->
						{#if c.change_type === 'A'}
							<span
								class="inline-flex h-4 w-4 flex-none items-center justify-center rounded"
								style="background: color-mix(in oklch, #10b981 18%, transparent); color: #10b981"
								aria-label={changeLabel(c.change_type)}
							>
								<PlusIcon class="h-3 w-3" />
							</span>
						{:else if c.change_type === 'M'}
							<span
								class="inline-flex h-4 w-4 flex-none items-center justify-center rounded"
								style="background: color-mix(in oklch, #f59e0b 18%, transparent); color: #f59e0b"
								aria-label={changeLabel(c.change_type)}
							>
								<PencilIcon class="h-3 w-3" />
							</span>
						{:else if c.change_type === 'D'}
							<span
								class="inline-flex h-4 w-4 flex-none items-center justify-center rounded"
								style="background: color-mix(in oklch, #ef4444 18%, transparent); color: #ef4444"
								aria-label={changeLabel(c.change_type)}
							>
								<MinusIcon class="h-3 w-3" />
							</span>
						{/if}

						<!-- file path -->
						<span class="text-muted-foreground truncate font-mono">{c.file_path}</span>
						<span class="text-muted-foreground">:</span>

						<!-- suite + name -->
						<span class="truncate font-mono font-medium">
							{#if c.suite}
								<span class="text-muted-foreground">{c.suite}::</span>
							{/if}<span>{c.name}</span>
						</span>

						<!-- lines -->
						<span class="text-muted-foreground ml-auto font-mono text-[10px]">
							L{c.start_line}–{c.end_line}
						</span>

						<!-- Test class chip (hidden for D cases — we don't classify those) -->
						{#if c.change_type !== 'D'}
							{@const s = classStyle(c.class, c.status)}
							{#if s}
								<span
									class="inline-flex items-center rounded-full px-2 py-0.5 text-[10px] font-semibold"
									style="background: color-mix(in oklch, {s.color} 16%, transparent); color: {s.color}; border: 1px solid color-mix(in oklch, {s.color} 30%, transparent)"
									title={chipTooltip(c)}
								>
									{s.label}
								</span>
							{:else}
								<span
									class="inline-flex items-center rounded-full px-2 py-0.5 text-[10px] font-medium italic animate-pulse bg-muted text-muted-foreground"
									title={chipTooltip(c)}
								>
									…
								</span>
							{/if}
						{/if}

						<!-- AI badge -->
						{#if c.ai_attributed}
							<span
								class="inline-flex items-center gap-0.5 rounded-full px-1.5 py-0.5 text-[10px] font-medium"
								style="background: color-mix(in oklch, #8b5cf6 15%, transparent); color: #8b5cf6"
								title="AI-attributed"
							>
								<BotIcon class="h-2.5 w-2.5" />
								AI
							</span>
						{/if}
					</a>
				</li>
			{/each}
		</ul>

		<!-- Footer -->
		<div
			class="border-border bg-muted/20 text-muted-foreground border-t px-4 py-1.5 text-[10px] flex items-center justify-between"
		>
			<span>engine v{resp.data.engine_version}</span>
			{#if resp.data.classifier}
				<span>
					Classified by
					<span class="font-mono">{resp.data.classifier.model}</span>
					(prompt {resp.data.classifier.prompt_version})
				</span>
			{/if}
		</div>
	</div>
{/if}
