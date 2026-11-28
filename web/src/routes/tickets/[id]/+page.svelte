<script lang="ts">
	import { page } from '$app/state';
	import { api } from '#lib/api.js';
	import { liveReload } from '#lib/live.svelte.js';
	import { resource } from '#lib/resource.svelte.js';
	import { loadClients } from '#lib/scope.svelte.js';
	import { ticketMeta, ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { can } from '#lib/session.svelte.js';
	import { askCascade } from '#lib/servicedesk/core.svelte.js';
	import { DONE } from '#lib/servicedesk/tickets.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { AgentSummary, Contact, Page, TicketDetail, TicketMeta } from '#lib/types.js';
	import type { DocRow } from '#lib/docs/types.js';
	import TicketTime from '#lib/components/work/TicketTime.svelte';
	import AgentsPanel from '#lib/components/ticket/AgentsPanel.svelte';
	import AttachmentsPanel from '#lib/components/ticket/AttachmentsPanel.svelte';
	import CascadePrompt from '#lib/components/ticket/CascadePrompt.svelte';
	import Composer from '#lib/components/ticket/Composer.svelte';
	import DocsPanel from '#lib/components/ticket/DocsPanel.svelte';
	import MergeModal from '#lib/components/ticket/MergeModal.svelte';
	import PropertiesPanel from '#lib/components/ticket/PropertiesPanel.svelte';
	import RelatedPanel from '#lib/components/ticket/RelatedPanel.svelte';
	import SlaPanel from '#lib/components/ticket/SlaPanel.svelte';
	import TicketChecklist from '#lib/components/ticket/TicketChecklist.svelte';
	import TicketHeader from '#lib/components/ticket/TicketHeader.svelte';
	import Timeline from '#lib/components/ticket/Timeline.svelte';
	import Async from '#lib/ui/Async.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';

	const id = $derived(page.params.id!);
	const res = resource(() => api.get<TicketDetail>(`/tickets/${id}`), { keep: false });
	liveReload(
		() => res.reload(),
		(e) => (e.type === 'ticket' && e.id === id) || ((e.type === 'agent' || e.type === 'alert') && !!res.data?.agents.some((a) => a.id === (e.type === 'agent' ? e.id : e.agent_id)) && !(e.type === 'agent' && e.last_metrics)),
		{ debounceMs: 600 }
	);

	let meta = $state<TicketMeta | null>(null);
	$effect(() => {
		loadClients();
		ticketMeta().then((m) => (meta = m));
	});
	const tech = $derived(can('technician'));

	// The client's contacts, agents and pages, for the pickers.
	let contacts = $state<Contact[]>([]);
	let clientAgents = $state<AgentSummary[]>([]);
	let clientDocs = $state<DocRow[]>([]);
	$effect(() => {
		const c = res.data?.client_id;
		contacts = [];
		clientAgents = [];
		clientDocs = [];
		if (!c || !tech) return;
		api.get<Contact[]>(`/contacts?client_id=${c}`).then((l) => res.data?.client_id === c && (contacts = l));
		api.get<Page<AgentSummary>>(`/agents?client_id=${c}&limit=500&sort=hostname`).then((p) => res.data?.client_id === c && (clientAgents = p.items));
		api.get<DocRow[]>(`/clients/${c}/docs`).then((l) => res.data?.client_id === c && (clientDocs = l));
	});

	async function patch(body: Record<string, unknown>, done?: string) {
		if (await attempt(() => api.patch(`/tickets/${id}`, body), done)) await res.reload();
	}

	/** A status change; resolving or closing a parent asks whether its open children follow. */
	async function setStatus(statusId: string) {
		const t = res.data!;
		const st = t.statuses.find((s) => s.id === statusId);
		let cascade = false;
		if (st && DONE.includes(st.category) && t.open_children) {
			const c = await askCascade(t.open_children, st.name);
			if (c === null) return res.reload();
			cascade = c;
		}
		if (!(await attempt(() => api.patch(`/tickets/${id}`, { status_id: statusId, ...(cascade ? { cascade: true } : {}) })))) return res.reload();
		await res.reload();
	}

	let merging = $state(false);
</script>

<svelte:head>{#if res.data}<title>{ticketNumber(res.data.number)} {res.data.subject}</title>{/if}</svelte:head>

<Async {res}>
	{#snippet skeleton()}
		<div class="mb-4 space-y-2"><Skeleton class="h-3 w-48" /><Skeleton class="h-7 w-96" /></div>
		<div class="grid gap-4 lg:grid-cols-[1fr_20rem]"><div class="card space-y-3 p-4"><Skeleton lines={8} /></div><div class="card p-4"><Skeleton lines={10} /></div></div>
	{/snippet}
	{#snippet children(t)}
		<TicketHeader {t} {tech} onpatch={patch} onstatus={setStatus} onmerge={() => (merging = true)} />

		<div class="grid gap-4 lg:grid-cols-[minmax(0,1fr)_21rem]">
			<!-- Timeline and composer -->
			<div class="min-w-0 space-y-4">
				<Timeline {t} {tech} />
				{#if tech && !t.merged_into}
					<Composer {t} onsent={() => res.reload()} />
				{/if}
			</div>

			<!-- Sidebar -->
			<aside class="space-y-4" aria-label="Ticket details">
				<PropertiesPanel {t} {meta} {tech} {contacts} onpatch={patch} onchange={() => res.reload()} />
				<RelatedPanel {t} {tech} onpatch={patch} />

				{#if tech && t.client_id}
					<TicketChecklist ticketId={t.id} clientId={t.client_id} contactId={t.contact_id} locked={!!t.merged_into || t.status_category === 'closed'} />
				{/if}

				{#if tech}
					<TicketTime ticketId={t.id} clientId={t.client_id} locked={!!t.merged_into || t.status_category === 'closed'} number={t.number} subject={t.subject} />
				{/if}

				<SlaPanel {t} />
				<AgentsPanel {t} {tech} {clientAgents} onchange={() => res.reload()} />
				<DocsPanel {t} {tech} {clientDocs} onchange={() => res.reload()} />
				<AttachmentsPanel {t} />
			</aside>
		</div>

		{#if merging}<MergeModal {t} onclose={() => (merging = false)} />{/if}
		<CascadePrompt />
	{/snippet}
</Async>
