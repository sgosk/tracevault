<script lang="ts">
	import { useFetch } from '$lib/hooks/use-fetch.svelte';
	import BotIcon from '@lucide/svelte/icons/bot';
	import FlaskConicalIcon from '@lucide/svelte/icons/flask-conical';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import PencilIcon from '@lucide/svelte/icons/pencil';
	import MinusIcon from '@lucide/svelte/icons/minus';

	interface TestCase {
		file_path: string;
		suite: string | null;
		name: string;
		change_type: 'A' | 'M' | 'D' | string;
		start_line: number;
		end_line: number;
		ai_attributed: boolean;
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

	interface TestCasesResponse {
		summary: TestCaseSummary;
		cases: TestCase[];
		engine_version: string;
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

	function changeLabel(t: string) {
		if (t === 'A') return 'added';
		if (t === 'M') return 'modified';
		if (t === 'D') return 'deleted';
		return t;
	}

	function codeHref(c: TestCase) {
		return `/orgs/${slug}/repos/${repoId}/code/${encodeURIComponent(c.file_path)}?ref=${commitSha}&line=${c.start_line}`;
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

			<!-- AI line -->
			<div class="mt-2 flex items-center justify-between text-xs">
				<span class="text-muted-foreground">
					{total} test case{total === 1 ? '' : 's'} changed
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
		<div class="border-border bg-muted/20 text-muted-foreground border-t px-4 py-1.5 text-[10px]">
			engine v{resp.data.engine_version}
		</div>
	</div>
{/if}
