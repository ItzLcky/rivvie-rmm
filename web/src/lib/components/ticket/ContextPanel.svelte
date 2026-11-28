<script lang="ts">
	import { Link2, Monitor } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { ago, plural } from '#lib/format.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { DeviceSuggestion, TicketContext, TicketDetail } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import Status from '#lib/components/Status.svelte';
	import BriefTickets from './BriefTickets.svelte';

	/** The contact's other tickets and the devices that are probably theirs (suggestions, with the reason). */
	let { t, ctx, tech, onchange }: { t: TicketDetail; ctx: TicketContext | null; tech: boolean; onchange: () => unknown } = $props();

	let tab = $state<'open' | 'closed'>('open');
	const why = (d: DeviceSuggestion) =>
		[d.by_mdm ? 'their device in Intune' : '', d.by_login ? `signed in as ${d.by_login}` : '', d.on_tickets ? `on ${plural(d.on_tickets, 'earlier ticket')}` : ''].filter(Boolean).join(' · ');
	async function link(d: DeviceSuggestion) {
		if (await attempt(() => api.post(`/tickets/${t.id}/agents`, { agent_id: d.id }), `${d.hostname} linked.`)) onchange();
	}
</script>

{#if t.contact_id}
	<section class="card" aria-labelledby="ctx-tickets-h">
		<header class="panel-head">
			<h2 id="ctx-tickets-h" class="panel-title">Their tickets</h2>
			{#if ctx}
				<div class="flex gap-1 text-xs" role="group" aria-label="Which tickets">
					<Button size="xs" variant={tab === 'open' ? 'secondary' : 'ghost'} aria-pressed={tab === 'open'} onclick={() => (tab = 'open')}>Open · {ctx.contact_open.length}</Button>
					<Button size="xs" variant={tab === 'closed' ? 'secondary' : 'ghost'} aria-pressed={tab === 'closed'} onclick={() => (tab = 'closed')}>Closed</Button>
				</div>
			{/if}
		</header>
		{#if !ctx}
			<div class="p-4"><Skeleton lines={2} /></div>
		{:else if (tab === 'open' ? ctx.contact_open : ctx.contact_closed).length}
			<BriefTickets items={tab === 'open' ? ctx.contact_open : ctx.contact_closed} label={tab === 'open' ? 'Their other open tickets' : 'Their last closed tickets'} when={tab === 'open' ? 'updated' : 'resolved'} />
		{:else}
			<p class="text-muted px-4 py-3 text-sm">{tab === 'open' ? 'No other open tickets.' : 'None closed yet.'}</p>
		{/if}
	</section>

	{#if ctx?.devices.length}
		<section class="card" aria-labelledby="ctx-devices-h">
			<header class="panel-head">
				<h2 id="ctx-devices-h" class="panel-title">Their devices</h2>
				<span class="text-muted text-xs">Suggested</span>
			</header>
			<ul class="divide-border divide-y">
				{#each ctx.devices as d (d.id)}
					<li class="flex items-center gap-2 px-4 py-2 text-sm">
						<Monitor class="text-muted size-4 shrink-0" aria-hidden="true" />
						<div class="min-w-0 flex-1">
							<div class="flex items-center gap-2"><a class="hover:text-accent truncate font-medium" href="/agents/{d.id}">{d.hostname}</a><Status online={d.online} /></div>
							<p class="text-muted truncate text-xs" title={why(d)}>{why(d)}{#if !d.online && d.last_seen} · seen {ago(d.last_seen)}{/if}</p>
						</div>
						{#if d.linked}
							<span class="text-muted text-xs">Linked</span>
						{:else if tech && !t.merged_into}
							<Button size="xs" icon={Link2} onclick={() => link(d)} aria-label="Link {d.hostname}">Link</Button>
						{/if}
					</li>
				{/each}
			</ul>
		</section>
	{/if}
{/if}
