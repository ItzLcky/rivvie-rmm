<script lang="ts">
	import { api } from '#lib/api.js';
	import { cx, num } from '#lib/format.js';
	import { resource } from '#lib/resource.svelte.js';
	import { withClient } from '#lib/scope.svelte.js';
	import type { DeskDashboard } from '#lib/servicedesk/types.js';
	import { qs } from '#lib/url.svelte.js';
	import MoreLink from '#lib/ui/MoreLink.svelte';

	/** The home dashboard's service desk card: the open queue in four numbers (T5). */
	let { clientId = '', class: klass = '' }: { clientId?: string; class?: string } = $props();
	const res = resource(() => api.get<DeskDashboard>(`/tickets/dashboard${qs({ client_id: clientId, days: 7, tz: Intl.DateTimeFormat().resolvedOptions().timeZone })}`));
	const figures = $derived(
		res.data
			? [
					{ label: 'Open', value: res.data.open, href: '?view=open', tone: '' },
					{ label: 'Unassigned', value: res.data.unassigned, href: '?view=unassigned', tone: 'text-warning' },
					{ label: 'Breaching SLA', value: res.data.breaching, href: '?view=breached', tone: 'text-danger' },
					{ label: 'Waiting on client', value: res.data.waiting_client, href: '?view=waiting', tone: '' }
				]
			: []
	);
</script>

{#if res.data}
	<section class={cx('card', klass)} aria-labelledby="desk-card-h">
		<header class="panel-head">
			<h2 id="desk-card-h" class="panel-title">Service desk</h2>
			<MoreLink href={withClient('/tickets/dashboard')}>Dashboard</MoreLink>
		</header>
		<ul class="divide-border grid grid-cols-2 divide-x sm:grid-cols-4">
			{#each figures as f (f.label)}
				<li>
					<a href={withClient(`/tickets${f.href}`)} class="hover:bg-hover/60 block px-4 py-3">
						<span class="text-muted block truncate text-xs font-medium">{f.label}</span>
						<span class={cx('mt-1 block text-xl font-semibold tabular', f.value ? f.tone : '')}>{num(f.value)}</span>
					</a>
				</li>
			{/each}
		</ul>
	</section>
{/if}
