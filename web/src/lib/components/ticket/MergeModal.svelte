<script lang="ts">
	import { goto } from '$app/navigation';
	import { api } from '#lib/api.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { Page, Ticket, TicketDetail } from '#lib/types.js';
	import Field from '#lib/ui/Field.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Modal from '#lib/ui/Modal.svelte';
	import TicketStatus from './TicketStatus.svelte';

	/** Find the ticket to keep and merge this one into it. */
	let { t, onclose }: { t: TicketDetail; onclose: () => void } = $props();

	let mergeQuery = $state('');
	let mergeHits = $state<Ticket[]>([]);
	$effect(() => {
		const q = mergeQuery.trim();
		if (!q) {
			mergeHits = [];
			return;
		}
		const timer = setTimeout(() => {
			api.get<Page<Ticket>>(`/tickets?view=all&limit=8&q=${encodeURIComponent(q)}`).then((p) => (mergeHits = p.items.filter((x) => x.id !== t.id && !x.merged_into)));
		}, 200);
		return () => clearTimeout(timer);
	});
	async function mergeInto(into: Ticket) {
		const ok = await confirmAction({
			title: `Merge ${ticketNumber(t.number)} into ${ticketNumber(into.number)}?`,
			message: `Its timeline, attachments, agents, linked pages and email thread move to ${ticketNumber(into.number)} (“${into.subject}”), and this ticket is closed. This can't be undone.`,
			confirmLabel: 'Merge'
		});
		if (ok && (await attempt(() => api.post(`/tickets/${t.id}/merge`, { into: into.id }), `Merged into ${ticketNumber(into.number)}.`))) {
			onclose();
			await goto(`/tickets/${into.id}`);
		}
	}
</script>

<Modal title="Merge {ticketNumber(t.number)} into…" description="Pick the ticket to keep. Everything on this one moves there." {onclose}>
	<Field label="Find a ticket" id="merge-q">
		<!-- svelte-ignore a11y_autofocus -->
		<Input id="merge-q" bind:value={mergeQuery} placeholder="T-10423 or words from the subject" autofocus autocomplete="off" />
	</Field>
	{#if mergeHits.length}
		<ul class="divide-border border-border mt-3 divide-y rounded-md border">
			{#each mergeHits as h (h.id)}
				<li>
					<button type="button" class="hover:bg-hover flex w-full items-center gap-2 px-3 py-2 text-left text-sm" onclick={() => mergeInto(h)}>
						<span class="text-muted font-mono text-xs">{ticketNumber(h.number)}</span>
						<span class="min-w-0 flex-1 truncate">{h.subject}</span>
						<TicketStatus name={h.status_name} category={h.status_category} />
					</button>
				</li>
			{/each}
		</ul>
	{:else if mergeQuery.trim()}
		<p class="text-muted mt-3 text-sm">No matching tickets.</p>
	{/if}
</Modal>
