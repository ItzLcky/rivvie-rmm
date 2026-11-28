<script lang="ts">
	import { BellRing, CornerLeftUp, GitMerge, Unlink } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { ago } from '#lib/format.js';
	import { ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { linkKinds } from '#lib/servicedesk/workspace.svelte.js';
	import { attempt, toast } from '#lib/toast.svelte.js';
	import type { Page, Ticket, TicketContext, TicketDetail, TicketLinkKind } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Select from '#lib/ui/Select.svelte';
	import SeverityBadge from '#lib/components/SeverityBadge.svelte';
	import BriefTickets from './BriefTickets.svelte';
	import TicketStatus from './TicketStatus.svelte';

	/**
	 * Everything the ticket is connected to: its parent or children (one level; resolving a parent
	 * can take its children along), linked tickets, tickets merged into it, tickets on the same
	 * devices in the last 30 days, and the alerts on its timeline.
	 */
	let {
		t,
		tech,
		ctx,
		focus = null,
		onpatch,
		onchange
	}: {
		t: TicketDetail;
		tech: boolean;
		ctx: TicketContext | null;
		/** Put the cursor in the link or parent form (from the header's actions). */
		focus?: 'link' | 'parent' | null;
		onpatch: (body: Record<string, unknown>, done?: string) => void;
		onchange: () => unknown;
	} = $props();

	const editable = $derived(tech && !t.merged_into);

	/** "T-10423", "10423" or words: the ticket it names. */
	async function find(q: string): Promise<Ticket | null> {
		const n = Number(q.replace(/^t-?/i, ''));
		const p = await api.get<Page<Ticket>>(`/tickets?view=all&limit=5&q=${encodeURIComponent(q)}`);
		return p.items.find((x) => x.number === n) ?? p.items[0] ?? null;
	}

	let parentQuery = $state('');
	let finding = $state(false);
	async function setParent(e: SubmitEvent) {
		e.preventDefault();
		const q = parentQuery.trim();
		if (!q) return;
		finding = true;
		try {
			const hit = await find(q);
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

	let linkQuery = $state('');
	let linkKind = $state<TicketLinkKind>('related');
	let linking = $state(false);
	async function addLink(e: SubmitEvent) {
		e.preventDefault();
		const q = linkQuery.trim();
		if (!q) return;
		linking = true;
		try {
			const hit = await find(q);
			if (!hit || hit.id === t.id) toast.error('No such ticket.');
			else if (await attempt(() => api.post(`/tickets/${t.id}/links`, { other_id: hit.id, kind: linkKind }), `Linked ${ticketNumber(hit.number)}.`)) {
				linkQuery = '';
				onchange();
			}
		} catch (err) {
			toast.error(err);
		} finally {
			linking = false;
		}
	}
	async function unlink(id: string, number: number) {
		if (await attempt(() => api.del(`/tickets/${t.id}/links/${id}`), `Unlinked ${ticketNumber(number)}.`)) onchange();
	}

	function focusIf(kind: 'link' | 'parent') {
		return (el: HTMLInputElement) => {
			if (focus === kind) el.focus();
		};
	}
</script>

<div class="space-y-4">
	<section class="card" aria-labelledby="rel-family-h">
		<header class="panel-head">
			<h2 id="rel-family-h" class="panel-title">Parent and children{#if t.children.length}<span class="text-muted ml-1.5 font-normal">{t.children.length - t.open_children} of {t.children.length} done</span>{/if}</h2>
		</header>
		{#if t.children.length}
			<div class="bg-sunken mx-4 mt-3 h-1.5 overflow-hidden rounded-full" role="progressbar" aria-label="Children done" aria-valuemin={0} aria-valuemax={t.children.length} aria-valuenow={t.children.length - t.open_children}>
				<div class="bg-success h-full" style:width="{((t.children.length - t.open_children) / t.children.length) * 100}%"></div>
			</div>
		{/if}
		{#if t.parent_id}
			<div class="flex items-center gap-2 px-4 py-2.5 text-sm">
				<CornerLeftUp class="text-muted size-4 shrink-0" aria-hidden="true" />
				<span class="min-w-0 flex-1 truncate">Child of <a class="link" href="/tickets/{t.parent_id}">{ticketNumber(t.parent_number ?? 0)}</a> <span class="text-muted">{t.parent_subject}</span></span>
				{#if editable}<IconButton size="sm" icon={Unlink} label="Stop being a child of {ticketNumber(t.parent_number ?? 0)}" onclick={() => onpatch({ parent_id: null })} />{/if}
			</div>
		{/if}
		{#if t.children.length}
			<ul class="divide-border mt-2 divide-y" aria-label="Child tickets">
				{#each t.children as c (c.id)}
					<li class="flex items-center gap-2 px-4 py-2 text-sm">
						<a class="text-muted font-mono text-xs" href="/tickets/{c.id}">{ticketNumber(c.number)}</a>
						<a class="hover:text-accent min-w-0 flex-1 truncate" href="/tickets/{c.id}">{c.subject}</a>
						{#if c.assignee_name}<span class="text-muted hidden text-xs sm:inline">{c.assignee_name}</span>{/if}
						<TicketStatus name={c.status_name} category={c.status_category} />
					</li>
				{/each}
			</ul>
		{/if}
		{#if editable && !t.parent_id && !t.children.length}
			<form class="flex gap-2 px-4 py-3" onsubmit={setParent}>
				<Input aria-label="Parent ticket" class="min-w-0 flex-1" bind:value={parentQuery} placeholder="Make it a child of T-…" autocomplete="off" {@attach focusIf('parent')} />
				<Button type="submit" loading={finding} disabled={!parentQuery.trim()}>Set parent</Button>
			</form>
		{:else if !t.parent_id && !t.children.length}
			<p class="text-muted px-4 py-3 text-sm">None.</p>
		{/if}
	</section>

	<section class="card" aria-labelledby="rel-links-h">
		<header class="panel-head"><h2 id="rel-links-h" class="panel-title">Linked tickets</h2></header>
		{#if t.links.length}
			<ul class="divide-border divide-y" aria-label="Linked tickets">
				{#each t.links as l (l.id)}
					<li class="flex items-center gap-2 px-4 py-2 text-sm">
						<span class="text-muted w-24 shrink-0 text-xs">{l.label}</span>
						<a class="text-muted font-mono text-xs" href="/tickets/{l.id}">{ticketNumber(l.number)}</a>
						<a class="hover:text-accent min-w-0 flex-1 truncate" href="/tickets/{l.id}">{l.subject}</a>
						<TicketStatus name={l.status_name} category={l.status_category} />
						{#if editable}<IconButton size="sm" icon={Unlink} label="Unlink {ticketNumber(l.number)}" onclick={() => unlink(l.id, l.number)} />{/if}
					</li>
				{/each}
			</ul>
		{:else if !editable}
			<p class="text-muted px-4 py-3 text-sm">None.</p>
		{/if}
		{#if editable}
			<form class="flex flex-wrap gap-2 px-4 py-3" onsubmit={addLink}>
				<Select aria-label="Kind of link" class="w-36" bind:value={linkKind} options={linkKinds} />
				<Input aria-label="Ticket to link" class="min-w-40 flex-1" bind:value={linkQuery} placeholder="T-… or words from its subject" autocomplete="off" {@attach focusIf('link')} />
				<Button type="submit" loading={linking} disabled={!linkQuery.trim()}>Link</Button>
			</form>
		{/if}
	</section>

	{#if t.merged.length}
		<section class="card" aria-labelledby="rel-merged-h">
			<header class="panel-head"><h2 id="rel-merged-h" class="panel-title">Merged into this one</h2></header>
			<ul class="divide-border divide-y">
				{#each t.merged as m (m.id)}
					<li class="flex items-center gap-2 px-4 py-2 text-sm">
						<GitMerge class="text-muted size-4 shrink-0" aria-hidden="true" />
						<a class="text-muted font-mono text-xs" href="/tickets/{m.id}">{ticketNumber(m.number)}</a>
						<span class="min-w-0 flex-1 truncate">{m.subject}</span>
						<span class="text-muted text-xs">{ago(m.merged_at)}</span>
					</li>
				{/each}
			</ul>
		</section>
	{/if}

	{#if ctx?.device_tickets.length}
		<section class="card" aria-labelledby="rel-devices-h">
			<header class="panel-head">
				<h2 id="rel-devices-h" class="panel-title">On the same devices</h2>
				<span class="text-muted text-xs">Last 30 days</span>
			</header>
			<BriefTickets items={ctx.device_tickets} label="Tickets on the same devices" when="created" />
		</section>
	{/if}

	{#if t.alerts.length}
		<section class="card" aria-labelledby="rel-alerts-h">
			<header class="panel-head"><h2 id="rel-alerts-h" class="panel-title">Alerts</h2></header>
			<ul class="divide-border divide-y">
				{#each t.alerts as a (a.id)}
					<li class="flex items-center gap-2 px-4 py-2 text-sm">
						<BellRing class="text-muted size-4 shrink-0" aria-hidden="true" />
						<SeverityBadge severity={a.severity as never} />
						<a class="hover:text-accent min-w-0 flex-1 truncate" href="/alerts/{a.id}">{a.title}</a>
						{#if a.hostname}<span class="text-muted hidden text-xs sm:inline">{a.hostname}</span>{/if}
						<span class="text-muted text-xs">{a.resolved ? 'Resolved' : `Open ${ago(a.opened_at)}`}</span>
					</li>
				{/each}
			</ul>
		</section>
	{/if}
</div>
