<script lang="ts">
	import { goto } from '$app/navigation';
	import { api } from '#lib/api.js';
	import { ago } from '#lib/format.js';
	import { ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { toast } from '#lib/toast.svelte.js';
	import type { Ticket, TicketDetail } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import Modal from '#lib/ui/Modal.svelte';

	/** Choose a message, reply or note to split off into a new ticket for the same client and contact. */
	let { t, onclose }: { t: TicketDetail; onclose: () => void } = $props();

	const entries = $derived(t.events.filter((e) => ['message', 'reply', 'note'].includes(e.kind)).reverse());
	let chosen = $state<number | null>(null);
	let busy = $state(false);
	async function split() {
		if (chosen === null) return;
		busy = true;
		try {
			const n = await api.post<Ticket>(`/tickets/${t.id}/split`, { event_id: chosen });
			toast.success(`Split into ${ticketNumber(n.number)}.`);
			onclose();
			await goto(`/tickets/${n.id}`);
		} catch (err) {
			toast.error(err);
		} finally {
			busy = false;
		}
	}
</script>

<Modal title="Split off an entry" description="It becomes the request of a new ticket, and its attachments move with it." {onclose} size="md">
	{#if entries.length}
		<fieldset class="max-h-96 space-y-2 overflow-y-auto">
			<legend class="sr-only">Entry to split off</legend>
			{#each entries as e (e.id)}
				<label class="border-border has-[:checked]:border-accent has-[:checked]:bg-accent-soft/40 flex cursor-pointer gap-3 rounded-md border p-3 text-sm">
					<input type="radio" name="split-entry" value={e.id} bind:group={chosen} class="mt-1" />
					<span class="min-w-0 flex-1">
						<span class="text-muted block text-xs">{e.author_name}, {ago(e.created_at)}</span>
						<span class="line-clamp-3 break-words whitespace-pre-wrap">{e.body || '(no text)'}</span>
					</span>
				</label>
			{/each}
		</fieldset>
	{:else}
		<p class="text-muted text-sm">There are no messages, replies or notes to split off yet.</p>
	{/if}
	{#snippet footer()}
		<Button variant="ghost" onclick={onclose}>Cancel</Button>
		<Button variant="primary" loading={busy} disabled={chosen === null} onclick={split}>Split</Button>
	{/snippet}
</Modal>
