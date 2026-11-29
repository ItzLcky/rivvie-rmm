<script lang="ts">
	import { datetime } from '#lib/format.js';
	import { targetLabels, until } from '#lib/servicedesk/sla.js';
	import { priorityOf } from '#lib/servicedesk/tickets.svelte.js';
	import type { TicketDetail } from '#lib/types.js';
	import Badge from '#lib/ui/Badge.svelte';
	import SlaBadge from './SlaBadge.svelte';

	/** The SLA policy's targets and where the ticket stands against each. Nothing without a policy. */
	let { t }: { t: TicketDetail } = $props();
</script>

{#if t.sla_policy_id}
	{@const rows = [
		{ key: 'respond' as const, by: t.respond_by, met: t.first_response_at },
		{ key: 'update' as const, by: t.update_by, met: null },
		{ key: 'resolve' as const, by: t.resolve_by, met: t.resolved_at }
	].filter((r) => r.by)}
	<section class="card p-4" aria-labelledby="sla-h">
		<header class="mb-3 flex items-center justify-between gap-2">
			<h2 id="sla-h" class="panel-title">Service level</h2>
			<SlaBadge ticket={t} />
		</header>
		<p class="text-muted mb-2 text-xs">{t.sla_policy_name}{#if t.sla_paused} · clock paused{/if}</p>
		{#if rows.length}
			<dl class="dl">
				{#each rows as r (r.key)}
					{@const missed = t.sla_breached.includes(r.key) || (!!r.met && new Date(r.met) > new Date(r.by!))}
					<dt>{targetLabels[r.key]}</dt>
					<dd title={datetime(r.by)}>
						{#if r.met}
							<Badge tone={missed ? 'danger' : 'success'}>{missed ? 'Missed' : 'Met'}</Badge>
						{:else if missed}
							<Badge tone="danger">Missed</Badge> <span class="text-muted text-xs">due {until(r.by!)}</span>
						{:else}
							{datetime(r.by)} <span class="text-muted block text-xs">{t.sla_paused ? 'paused' : until(r.by!)}</span>
						{/if}
					</dd>
				{/each}
			</dl>
		{:else}
			<p class="text-muted text-sm">No targets for {priorityOf(t.priority).short} in this policy.</p>
		{/if}
	</section>
{/if}
