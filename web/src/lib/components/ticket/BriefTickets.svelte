<script lang="ts">
	import { ago } from '#lib/format.js';
	import { ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import type { BriefTicket } from '#lib/types.js';
	import TicketStatus from './TicketStatus.svelte';

	/** A short list of tickets: subject, then number, status and when (fits a narrow column). */
	let { items, label, when = 'updated' }: { items: BriefTicket[]; label: string; when?: 'updated' | 'created' | 'resolved' } = $props();
</script>

<ul class="divide-border divide-y" aria-label={label}>
	{#each items as x (x.id)}
		<li class="px-4 py-2 text-sm">
			<a class="hover:text-accent line-clamp-2 break-words" href="/tickets/{x.id}">{x.subject}</a>
			<div class="text-muted mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs">
				<span class="font-mono">{ticketNumber(x.number)}</span>
				<TicketStatus name={x.status_name} category={x.status_category} />
				<span>{ago(when === 'resolved' ? (x.resolved_at ?? x.updated_at) : when === 'created' ? x.created_at : x.updated_at)}</span>
			</div>
		</li>
	{/each}
</ul>
