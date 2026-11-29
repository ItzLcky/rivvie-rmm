<script lang="ts">
	import { untrack } from 'svelte';
	import { BookOpen, Globe, Lock } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { plural } from '#lib/format.js';
	import { resource } from '#lib/resource.svelte.js';
	import { articleLink, insertIntoComposer } from '#lib/servicedesk/comms.svelte.js';
	import type { KbSuggestion } from '#lib/servicedesk/types.js';
	import { toast } from '#lib/toast.svelte.js';
	import type { KbArticle, TicketDetail } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';

	/**
	 * Knowledge base articles like this ticket (its subject and category), with how often each
	 * was used. A public one goes into the reply as a link the client can open; any one as text.
	 */
	let { t, tech }: { t: TicketDetail; tech: boolean } = $props();
	const list = resource(() => api.get<KbSuggestion[]>(`/tickets/${t.id}/kb-suggestions`));
	// Refetch when the subject or category changes.
	let last = untrack(() => `${t.id}|${t.subject}|${t.category_id}`);
	$effect(() => {
		const now = `${t.id}|${t.subject}|${t.category_id}`;
		if (now !== last) {
			last = now;
			list.reload();
		}
	});

	async function insert(a: KbSuggestion, kind: 'link' | 'content') {
		let text = articleLink(a);
		if (kind === 'content') {
			try {
				text = (await api.get<KbArticle>(`/kb/${a.id}`)).body ?? '';
			} catch (e) {
				toast.error(e);
				return;
			}
		}
		insertIntoComposer(text);
		api.post(`/tickets/${t.id}/kb-uses`, { article_id: a.id, kind }).then(() => list.reload()).catch(() => {});
	}
	const canInsert = $derived(tech && !t.merged_into && t.status_category !== 'closed');
</script>

<section class="card" aria-labelledby="kb-h">
	<header class="border-border flex min-h-12 items-center justify-between border-b px-4 py-3">
		<h2 id="kb-h" class="panel-title">Suggested articles</h2>
	</header>
	{#if list.loading && !list.data}
		<div class="p-4"><Skeleton lines={3} /></div>
	{:else if list.data?.length}
		<ul class="divide-border divide-y">
			{#each list.data as a (a.id)}
				<li class="px-4 py-2.5">
					<div class="flex items-start gap-2">
						{#if a.public}<Globe class="text-muted mt-0.5 size-3.5 shrink-0" aria-label="Public" />{:else}<Lock class="text-muted mt-0.5 size-3.5 shrink-0" aria-label="Internal" />{/if}
						<div class="min-w-0 flex-1">
							<a class="hover:text-accent block truncate text-sm font-medium" href="/kb/{a.id}" target="_blank" rel="noopener" title={a.title}>{a.title}</a>
							<p class="text-muted truncate text-xs">
								{[a.category || 'Uncategorised', a.uses ? `used on ${plural(a.uses, 'ticket')}` : '', a.used_here ? 'used here' : ''].filter(Boolean).join(' · ')}
							</p>
						</div>
					</div>
					{#if canInsert}
						<div class="mt-1.5 flex gap-1 pl-5">
							{#if a.public}<Button size="xs" variant="ghost" onclick={() => insert(a, 'link')}>Insert link</Button>{/if}
							<Button size="xs" variant="ghost" onclick={() => insert(a, 'content')}>Insert text</Button>
						</div>
					{/if}
				</li>
			{/each}
		</ul>
	{:else}
		<p class="text-muted flex items-center gap-2 px-4 py-3 text-sm"><BookOpen class="size-4 shrink-0" aria-hidden="true" />No articles match this ticket.</p>
	{/if}
</section>
