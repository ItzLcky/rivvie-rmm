<script lang="ts">
	import { goto } from '$app/navigation';
	import { Pencil, Play, Plus, Repeat, Trash2 } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import RecurringModal from '#lib/components/ticket/RecurringModal.svelte';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { ago, datetime } from '#lib/format.js';
	import { resource } from '#lib/resource.svelte.js';
	import { ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { can } from '#lib/session.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { TicketSchedule } from '#lib/types.js';
	import Async from '#lib/ui/Async.svelte';
	import Badge from '#lib/ui/Badge.svelte';
	import Breadcrumbs from '#lib/ui/Breadcrumbs.svelte';
	import Button from '#lib/ui/Button.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';

	const list = resource(() => api.get<TicketSchedule[]>('/ticket-schedules'));
	let editing = $state<TicketSchedule | null | undefined>(undefined);

	async function runNow(s: TicketSchedule) {
		let r: { id: string; number: number } | undefined;
		await attempt(async () => void (r = await api.post<{ id: string; number: number }>(`/ticket-schedules/${s.id}/run`)), `${s.name}: ticket opened.`);
		if (r) goto(`/tickets/${r.id}`);
	}
	async function remove(s: TicketSchedule) {
		const ok = await confirmAction({ title: `Delete ${s.name}?`, message: 'Tickets it already opened stay.', confirmLabel: 'Delete', danger: true });
		if (ok && (await attempt(() => api.del(`/ticket-schedules/${s.id}`), `${s.name} deleted.`))) list.reload();
	}
</script>

<Breadcrumbs items={[{ label: 'Tickets', href: '/tickets' }, { label: 'Recurring' }]} />
<PageHeader title="Recurring tickets" description="Tickets opened on a schedule: maintenance, reviews, checks.">
	{#snippet actions()}{#if can('technician')}<Button variant="primary" icon={Plus} onclick={() => (editing = null)}>Add recurring ticket</Button>{/if}{/snippet}
</PageHeader>

<section class="card max-w-5xl" aria-label="Recurring tickets">
	<Async res={list} compact>
		{#snippet children(rows)}
			{#if rows.length}
				<ul class="divide-border divide-y">
					{#each rows as s (s.id)}
						<li class="flex flex-wrap items-center gap-3 px-5 py-3 text-sm sm:flex-nowrap">
							<div class="min-w-0 flex-1">
								<div class="flex flex-wrap items-center gap-2 font-medium">
									{s.name}
									{#if !s.enabled}<Badge tone="neutral">Off</Badge>{/if}
								</div>
								<div class="text-muted truncate text-xs">
									{s.client_name}{s.board_name ? ` · ${s.board_name}` : ''}{s.assignee_name ? ` · ${s.assignee_name}` : s.pool_name ? ` · ${s.pool_name} pool` : ''} · <span class="font-mono">{s.cron}</span>
									{s.timezone}
								</div>
								<div class="text-muted text-xs">
									{s.enabled && s.next_run_at ? `Next due ${datetime(s.next_run_at)}` : 'Not scheduled'}
									{#if s.last_ticket_id}· last <a class="link" href="/tickets/{s.last_ticket_id}">{ticketNumber(s.last_ticket_number ?? 0)}</a> {s.last_run_at ? ago(s.last_run_at) : ''}{/if}
								</div>
							</div>
							<div class="flex items-center gap-1">
								<IconButton icon={Play} size="sm" label="Open {s.name}'s ticket now" onclick={() => runNow(s)} />
								<IconButton icon={Pencil} size="sm" label="Edit {s.name}" onclick={() => (editing = s)} />
								<IconButton icon={Trash2} size="sm" variant="danger-ghost" label="Delete {s.name}" onclick={() => remove(s)} />
							</div>
						</li>
					{/each}
				</ul>
			{:else}
				<EmptyState icon={Repeat} title="No recurring tickets" description="Open a ticket every month to review backups, or every quarter to check licences." />
			{/if}
		{/snippet}
	</Async>
</section>

{#if editing !== undefined}
	<RecurringModal schedule={editing ?? undefined} onclose={() => (editing = undefined)} onsaved={() => list.reload()} />
{/if}
