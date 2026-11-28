<script lang="ts">
	import { goto } from '$app/navigation';
	import { api } from '#lib/api.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { toast } from '#lib/toast.svelte.js';
	import type { Ticket, TicketDetail, TicketEvent } from '#lib/types.js';
	import TimelineEvent from './TimelineEvent.svelte';

	/** The ticket's timeline, oldest first. */
	let { t, tech }: { t: TicketDetail; tech: boolean } = $props();

	async function splitOff(e: TicketEvent) {
		const ok = await confirmAction({
			title: 'Split into a new ticket?',
			message: 'This entry becomes the request of a new ticket for the same client and contact, and its attachments move with it.',
			confirmLabel: 'Split'
		});
		if (!ok) return;
		try {
			const n = await api.post<Ticket>(`/tickets/${t.id}/split`, { event_id: e.id });
			toast.success(`Split into ${ticketNumber(n.number)}.`);
			await goto(`/tickets/${n.id}`);
		} catch (err) {
			toast.error(err);
		}
	}
</script>

<ol class="space-y-3" aria-label="Timeline">
	{#each t.events as e (e.id)}
		<li>
			<TimelineEvent {e} {t} {tech} onsplit={splitOff} />
		</li>
	{/each}
</ol>
