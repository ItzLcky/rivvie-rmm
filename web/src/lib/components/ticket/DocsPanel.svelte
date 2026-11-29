<script lang="ts">
	import { ExternalLink, FileText, Unlink } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { ago, datetime } from '#lib/format.js';
	import { resource } from '#lib/resource.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { TicketDetail, TicketDoc } from '#lib/types.js';
	import { agentLoader, docContext, docPageHref } from '#lib/docs/context.js';
	import type { DocDetail, DocRow } from '#lib/docs/types.js';
	import Async from '#lib/ui/Async.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import Drawer from '#lib/ui/Drawer.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import DocCredentials from '#lib/components/docs/DocCredentials.svelte';
	import DocView from '#lib/components/docs/DocView.svelte';

	/** Linked documentation pages, read in a drawer without leaving the ticket. */
	let { t, tech, clientDocs, onchange }: { t: TicketDetail; tech: boolean; clientDocs: DocRow[]; onchange: () => unknown } = $props();

	async function linkDoc(docId: string) {
		if (docId && (await attempt(() => api.post(`/tickets/${t.id}/docs`, { doc_id: docId })))) onchange();
	}
	async function unlinkDoc(d: TicketDoc) {
		if (await attempt(() => api.del(`/tickets/${t.id}/docs/${d.id}`), `${d.title} unlinked.`)) onchange();
	}
	/** The page open in the drawer, read without leaving the ticket. */
	let peek = $state<string | null>(null);
	const peekDoc = resource(() => (peek ? api.get<DocDetail>(`/docs/${peek}`) : Promise.resolve(null)), { keep: false });
	const docAgents = new Map<string, ReturnType<typeof agentLoader>>();
	function agentsOf(clientId: string) {
		let l = docAgents.get(clientId);
		if (!l) docAgents.set(clientId, (l = agentLoader(clientId)));
		return l;
	}
	function openPeek(e: MouseEvent, docId: string) {
		if (e.ctrlKey || e.metaKey || e.shiftKey || e.altKey || e.button) return;
		e.preventDefault();
		peek = docId;
	}
</script>

<section class="card" aria-labelledby="docs-h">
	<header class="border-border flex items-center justify-between min-h-12 border-b px-4 py-3">
		<h2 id="docs-h" class="panel-title">Documentation</h2>
	</header>
	{#if t.docs.length}
		<ul class="divide-border divide-y">
			{#each t.docs as d (d.id)}
				<li class="flex items-center gap-2 px-4 py-2.5">
					<FileText class="text-muted size-4 shrink-0" aria-hidden="true" />
					<div class="min-w-0 flex-1">
						<a class="hover:text-accent block truncate font-medium" href={docPageHref(t.client_id ?? '', d.id)} onclick={(e) => openPeek(e, d.id)} aria-haspopup="dialog">{d.title}</a>
						<p class="text-muted truncate text-xs">{d.category || 'Uncategorised'} · saved <time datetime={d.updated_at} title={datetime(d.updated_at)}>{ago(d.updated_at)}</time></p>
					</div>
					{#if tech && !t.merged_into}<IconButton size="sm" icon={Unlink} label="Unlink {d.title}" onclick={() => unlinkDoc(d)} />{/if}
				</li>
			{/each}
		</ul>
	{:else}
		<EmptyState compact title="No pages linked" description={t.client_id ? 'Link the runbooks and network notes this ticket needs, to read them here.' : 'Choose a client first.'} />
	{/if}
	{#if tech && t.client_id && !t.merged_into}
		<div class="border-border border-t px-4 py-3">
			{#key t.docs.length}
				<Combobox
					label="Link a page"
					value=""
					placeholder="Link a page…"
					items={clientDocs.filter((d) => !t.docs.some((x) => x.id === d.id)).map((d) => ({ value: d.id, label: d.title, hint: d.category || undefined }))}
					onchange={linkDoc}
				/>
			{/key}
		</div>
	{/if}
</section>

<Drawer open={!!peek} title="Documentation" side="right" width="w-[44rem]" onclose={() => (peek = null)}>
	<Async res={peekDoc}>
		{#snippet skeleton()}
			<div class="space-y-4 px-5 pb-6" aria-busy="true">
				<span class="sr-only">Loading page</span>
				<Skeleton class="h-3 w-24" /><Skeleton class="h-6 w-64" /><Skeleton class="h-4 w-full" lines={6} />
			</div>
		{/snippet}
		{#snippet children(d)}
			{#if d}
				{@const ctx = docContext(d, agentsOf(d.client_id), { docHref: (x) => docPageHref(d.client_id, x), openDoc: (x) => (peek = x) })}
				<article aria-labelledby="peek-title">
					<header class="border-border flex flex-wrap items-start justify-between gap-x-4 gap-y-3 border-b px-5 pb-4">
						<div class="min-w-0">
							<p class="eyebrow">{d.category || 'Uncategorised'}</p>
							<h2 id="peek-title" class="mt-1 text-xl font-medium break-words">{d.title}</h2>
							<p class="text-muted mt-1 text-xs">
								Saved <time datetime={d.updated_at} title={datetime(d.updated_at)}>{ago(d.updated_at)}</time>{d.updated_by_name ? ` by ${d.updated_by_name}` : ''}
							</p>
						</div>
						<Button size="sm" icon={ExternalLink} href={docPageHref(d.client_id, d.id)}>Open page</Button>
					</header>
					<DocCredentials doc={d} {ctx} class="px-5" />
					<div class="px-5 py-5"><DocView source={d.body} {ctx} /></div>
				</article>
			{/if}
		{/snippet}
	</Async>
</Drawer>
