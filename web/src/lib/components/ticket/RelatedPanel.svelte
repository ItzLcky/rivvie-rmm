<script lang="ts">
	import { CornerLeftUp, Unlink } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { toast } from '#lib/toast.svelte.js';
	import type { Page, Ticket, TicketDetail } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';
	import TicketStatus from './TicketStatus.svelte';

	/** Parent and child tickets (one level). Resolving a parent can take its children along. */
	let { t, tech, onpatch }: { t: TicketDetail; tech: boolean; onpatch: (body: Record<string, unknown>, done?: string) => void } = $props();

	const editable = $derived(tech && !t.merged_into);
	let parentQuery = $state('');
	let finding = $state(false);
	async function setParent(e: SubmitEvent) {
		e.preventDefault();
		const q = parentQuery.trim();
		if (!q) return;
		finding = true;
		try {
			const n = Number(q.replace(/^t-?/i, ''));
			const p = await api.get<Page<Ticket>>(`/tickets?view=all&limit=1&q=${encodeURIComponent(q)}`);
			const hit = p.items.find((x) => x.number === n) ?? p.items[0];
			if (!hit || hit.id === t.id) toast.error('No such ticket.');
			else {
				onpatch({ parent_id: hit.id }, `Now a child of ${ticketNumber(hit.number)}.`);
				parentQuery = '';
			}
		} catch (err) {
			toast.error(err);
		} finally {
			finding = false;
		}
	}
</script>

{#if t.parent_id || t.children.length || editable}
	<section class="card" aria-labelledby="related-h">
		<header class="border-border flex min-h-12 items-center justify-between border-b px-4 py-3">
			<h2 id="related-h" class="panel-title">Parent and children{#if t.children.length}<span class="text-muted ml-1.5 font-normal">{t.children.length - t.open_children}/{t.children.length} done</span>{/if}</h2>
		</header>
		{#if t.parent_id}
			<div class="flex items-center gap-2 px-4 py-2.5 text-sm">
				<CornerLeftUp class="text-muted size-4 shrink-0" aria-hidden="true" />
				<span class="min-w-0 flex-1 truncate">Child of <a class="link" href="/tickets/{t.parent_id}">{ticketNumber(t.parent_number ?? 0)}</a> <span class="text-muted">{t.parent_subject}</span></span>
				{#if editable}<IconButton size="sm" icon={Unlink} label="Stop being a child of {ticketNumber(t.parent_number ?? 0)}" onclick={() => onpatch({ parent_id: null })} />{/if}
			</div>
		{/if}
		{#if t.children.length}
			<ul class="divide-border border-border divide-y border-t first:border-t-0" aria-label="Child tickets">
				{#each t.children as c (c.id)}
					<li class="flex items-center gap-2 px-4 py-2 text-sm">
						<a class="text-muted font-mono text-xs" href="/tickets/{c.id}">{ticketNumber(c.number)}</a>
						<a class="hover:text-accent min-w-0 flex-1 truncate" href="/tickets/{c.id}">{c.subject}</a>
						<TicketStatus name={c.status_name} category={c.status_category} />
					</li>
				{/each}
			</ul>
		{/if}
		{#if editable && !t.parent_id && !t.children.length}
			<form class="flex gap-2 px-4 py-3" onsubmit={setParent}>
				<Input aria-label="Parent ticket" class="min-w-0 flex-1" bind:value={parentQuery} placeholder="Make a child of T-…" autocomplete="off" />
				<Button type="submit" loading={finding} disabled={!parentQuery.trim()}>Link</Button>
			</form>
		{:else if !t.parent_id && !t.children.length}
			<p class="text-muted px-4 py-3 text-sm">None.</p>
		{/if}
	</section>
{/if}
