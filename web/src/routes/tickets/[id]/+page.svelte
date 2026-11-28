<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { untrack } from 'svelte';
	import { MessageSquareWarning, PenLine } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { plural } from '#lib/format.js';
	import { liveReload } from '#lib/live.svelte.js';
	import { resource } from '#lib/resource.svelte.js';
	import { loadClients } from '#lib/scope.svelte.js';
	import { askCascade } from '#lib/servicedesk/core.svelte.js';
	import { DONE, ticketMeta, ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { names, neighbours, presence } from '#lib/servicedesk/workspace.svelte.js';
	import { can, session } from '#lib/session.svelte.js';
	import { attempt, toast } from '#lib/toast.svelte.js';
	import { param, setParams } from '#lib/url.svelte.js';
	import type { AgentSummary, Contact, Page, Ticket, TicketContext, TicketDetail, TicketMeta } from '#lib/types.js';
	import type { DocRow } from '#lib/docs/types.js';
	import ActivityLog from '#lib/components/ticket/ActivityLog.svelte';
	import AgentsPanel from '#lib/components/ticket/AgentsPanel.svelte';
	import ApprovalsPanel from '#lib/components/ticket/ApprovalsPanel.svelte';
	import AttachmentsPanel from '#lib/components/ticket/AttachmentsPanel.svelte';
	import CascadePrompt from '#lib/components/ticket/CascadePrompt.svelte';
	import Composer from '#lib/components/ticket/Composer.svelte';
	import ContextPanel from '#lib/components/ticket/ContextPanel.svelte';
	import KnowledgePanel from '#lib/components/ticket/KnowledgePanel.svelte';
	import DocsPanel from '#lib/components/ticket/DocsPanel.svelte';
	import MergeModal from '#lib/components/ticket/MergeModal.svelte';
	import PinnedSummary from '#lib/components/ticket/PinnedSummary.svelte';
	import ProjectTaskModal from '#lib/components/ticket/ProjectTaskModal.svelte';
	import RecurringModal from '#lib/components/ticket/RecurringModal.svelte';
	import PropertiesPanel from '#lib/components/ticket/PropertiesPanel.svelte';
	import RelatedPanel from '#lib/components/ticket/RelatedPanel.svelte';
	import SlaPanel from '#lib/components/ticket/SlaPanel.svelte';
	import SplitModal from '#lib/components/ticket/SplitModal.svelte';
	import TicketChecklist from '#lib/components/ticket/TicketChecklist.svelte';
	import TicketHeader, { type HeaderAction } from '#lib/components/ticket/TicketHeader.svelte';
	import TimeCharges from '#lib/components/ticket/TimeCharges.svelte';
	import Timeline from '#lib/components/ticket/Timeline.svelte';
	import WhoPanel from '#lib/components/ticket/WhoPanel.svelte';
	import Async from '#lib/ui/Async.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import Tabs, { type TabItem } from '#lib/ui/Tabs.svelte';

	const id = $derived(page.params.id!);
	const res = resource(() => api.get<TicketDetail>(`/tickets/${id}`), { keep: false });
	const ctx = resource(() => api.get<TicketContext>(`/tickets/${id}/context`));
	liveReload(
		() => {
			res.reload();
			ctx.reload();
		},
		(e) => (e.type === 'ticket' && e.id === id) || ((e.type === 'agent' || e.type === 'alert') && !!res.data?.agents.some((a) => a.id === (e.type === 'agent' ? e.id : e.agent_id)) && !(e.type === 'agent' && e.last_metrics)),
		{ debounceMs: 600 }
	);
	const reload = () => Promise.all([res.reload(), ctx.reload()]);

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

	// Previous / next through the list the ticket was opened from (sessionStorage `tickets:list-query`).
	let nav = $state<{ prev: Ticket | null; next: Ticket | null; position: number; total: number } | null>(null);
	$effect(() => {
		const t = id;
		nav = null;
		neighbours(t)
			.then((n) => t === id && (nav = n))
			.catch(() => {});
	});

	async function patch(body: Record<string, unknown>, done?: string) {
		if (await attempt(() => api.patch(`/tickets/${id}`, body), done)) await reload();
		else await res.reload();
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
		await attempt(() => api.patch(`/tickets/${id}`, { status_id: statusId, ...(cascade ? { cascade: true } : {}) }), `Now ${st?.name ?? 'changed'}.`);
		await res.reload();
	}

	async function follow(on: boolean) {
		if (await attempt(() => (on ? api.post(`/tickets/${id}/follow`) : api.del(`/tickets/${id}/follow`)), on ? 'Following.' : 'Not following any more.')) await res.reload();
	}

	// --- layout: three columns when there's room, else tabs ---------------------------------------------
	/** ≥ 85rem: client | ticket | properties. ≥ 64rem: ticket | properties, the client column as a tab. Below: all tabs. */
	let width = $state<'wide' | 'medium' | 'narrow'>('wide');
	$effect(() => {
		const wide = window.matchMedia('(min-width: 85rem)');
		const medium = window.matchMedia('(min-width: 64rem)');
		const set = () => (width = wide.matches ? 'wide' : medium.matches ? 'medium' : 'narrow');
		set();
		wide.addEventListener('change', set);
		medium.addEventListener('change', set);
		return () => {
			wide.removeEventListener('change', set);
			medium.removeEventListener('change', set);
		};
	});
	const requested = $derived(param('tab', 'conversation'));
	const tab = $derived((requested === 'details' && width !== 'narrow') || (requested === 'client' && width === 'wide') ? 'conversation' : requested);
	const tabs = $derived.by<TabItem[]>(() => {
		const t = res.data;
		return [
			{ value: 'conversation', label: 'Conversation' },
			{ value: 'details', label: 'Details', hidden: width !== 'narrow' },
			{ value: 'client', label: t?.client_id ? 'Client' : 'Requester', hidden: width === 'wide' },
			{ value: 'tasks', label: 'Tasks', hidden: !tech || !t?.client_id },
			// Short labels, so the strip fits beside both side columns at 1440px.
			{ value: 'time', label: 'Time', title: 'Time and charges', hidden: !tech },
			{ value: 'related', label: 'Related', count: t ? t.children.length + t.links.length + (t.parent_id ? 1 : 0) || undefined : undefined },
			// When it has a chain, its type needs one, or someone asked for one from the header.
			{ value: 'approvals', label: 'Approvals', hidden: !tech || !(t && (t.approval_state !== 'none' || requested === 'approvals' || meta?.types.find((x) => x.id === t.type_id)?.requires_approval)) },
			{ value: 'activity', label: 'Activity' }
		];
	});
	const showTab = (v: string) => setParams({ tab: v === 'conversation' ? null : v });

	// --- header actions ---------------------------------------------------------------------------
	let merging = $state(false);
	let splitting = $state(false);
	let projecting = $state(false);
	let recurring = $state(false);
	let relatedFocus = $state<'link' | 'parent' | null>(null);
	async function action(a: HeaderAction) {
		if (a === 'merge') merging = true;
		else if (a === 'split') splitting = true;
		else if (a === 'project') projecting = true;
		else if (a === 'recurring') recurring = true;
		else if (a === 'approval') await showTab('approvals');
		else if (a === 'link' || a === 'parent') {
			relatedFocus = a;
			await showTab('related');
		} else if (a === 'kb') {
			try {
				const r = await api.post<{ id: string }>(`/tickets/${id}/kb`, {});
				toast.success('Draft article written. Edit it and choose who sees it.');
				await goto(`/kb/${r.id}`);
			} catch (err) {
				toast.error(err);
			}
		}
	}

	// --- presence and "a reply arrived while you were writing" --------------------------------------------
	/** The composer has text in it (read from its input events, not from inside it). */
	let drafting = $state(false);
	/** The newest timeline entry when the current draft was started. */
	let seenUpTo = $state(0);
	const lastEventId = $derived(res.data?.events.at(-1)?.id ?? 0);
	function composerInput(e: Event) {
		const el = e.target as HTMLTextAreaElement | HTMLInputElement | null;
		if (!el || el.tagName !== 'TEXTAREA') return;
		const now = el.value.trim() !== '';
		if (now && !drafting) seenUpTo = untrack(() => lastEventId);
		drafting = now;
	}
	const people = presence(() => id, () => drafting);
	const arrived = $derived(
		drafting && res.data ? res.data.events.filter((e) => e.id > seenUpTo && ['message', 'reply', 'note'].includes(e.kind) && e.author_id !== session.user?.id) : []
	);
	let timelineEnd = $state<HTMLElement | null>(null);
	function showArrived() {
		seenUpTo = lastEventId;
		timelineEnd?.scrollIntoView({ behavior: 'smooth', block: 'end' });
	}
	$effect(() => {
		// A new ticket: start clean.
		void id;
		drafting = false;
		seenUpTo = 0;
	});
</script>

<svelte:head>{#if res.data}<title>{ticketNumber(res.data.number)} {res.data.subject}</title>{/if}</svelte:head>

<Async {res}>
	{#snippet skeleton()}
		<div class="mb-4 space-y-2"><Skeleton class="h-3 w-48" /><Skeleton class="h-7 w-96" /><Skeleton class="h-8 w-80" /></div>
		<div class="grid gap-4 lg:grid-cols-[minmax(0,1fr)_19rem]"><div class="card space-y-3 p-4"><Skeleton lines={8} /></div><div class="card p-4"><Skeleton lines={10} /></div></div>
	{/snippet}
	{#snippet children(t)}
		<TicketHeader {t} {tech} others={people.others} {nav} workflow={meta?.workflow} onpatch={patch} onstatus={setStatus} onfollow={follow} onaction={action} />

		{#if width !== 'wide'}<Tabs label="Ticket" items={tabs} value={tab} onchange={showTab} class="mb-4 print:hidden" />{/if}

		<div class="grid items-start gap-4 lg:grid-cols-[minmax(0,1fr)_19rem] min-[85rem]:grid-cols-[17rem_minmax(0,1fr)_19rem]">
			<!-- Left: who and what (a tab below 85rem). -->
			{#if width === 'wide' || tab === 'client'}
				<aside class="min-w-0 space-y-4 min-[85rem]:order-first" aria-label="Client and contact">
					<WhoPanel {t} {tech} {contacts} onpatch={patch} />
					<ContextPanel {t} ctx={ctx.data ?? null} {tech} onchange={reload} />
					<AgentsPanel {t} {tech} {clientAgents} onchange={reload} />
					<DocsPanel {t} {tech} {clientDocs} onchange={reload} />
					<KnowledgePanel {t} {tech} />
				</aside>
			{/if}

			<!-- Centre: the tabs. -->
			{#if tab !== 'client' && tab !== 'details'}
				<div class="min-w-0 space-y-4">
					{#if width === 'wide'}<Tabs label="Ticket" items={tabs} value={tab} onchange={showTab} class="print:hidden" />{/if}
					{#if tab === 'conversation'}
						<PinnedSummary {t} {tech} onchange={() => res.reload()} />
						<Timeline {t} {tech} />
						<div bind:this={timelineEnd}></div>
						{#if tech && !t.merged_into}
							{#if people.replying.length}
								<p class="border-warning/40 bg-warning-soft text-warning flex items-center gap-2 rounded-md border px-3 py-2 text-sm" role="status">
									<PenLine class="size-4 shrink-0" aria-hidden="true" />{names(people.replying)} {people.replying.length === 1 ? 'is' : 'are'} replying.
								</p>
							{/if}
							{#if arrived.length}
								<div class="border-info/40 bg-info-soft text-info flex flex-wrap items-center gap-2 rounded-md border px-3 py-2 text-sm" role="status">
									<MessageSquareWarning class="size-4 shrink-0" aria-hidden="true" />
									<span class="min-w-0 flex-1">{arrived.length === 1 ? `${arrived[0].author_name} wrote` : `${plural(arrived.length, 'new entry', 'new entries')} arrived`} while you were writing.</span>
									<Button size="xs" onclick={showArrived}>Show</Button>
								</div>
							{/if}
							<div oninput={composerInput} role="presentation">
								<Composer
									{t}
									onsent={() => {
										drafting = false;
										return reload();
									}}
								/>
							</div>
						{/if}
					{:else if tab === 'tasks' && t.client_id}
						<TicketChecklist ticketId={t.id} clientId={t.client_id} contactId={t.contact_id} locked={!!t.merged_into || t.status_category === 'closed'} techs={(meta?.technicians ?? []).filter((x) => !x.client_ids || x.client_ids.includes(t.client_id!))} />
					{:else if tab === 'time'}
						<TimeCharges {t} {tech} onpatch={patch} />
					{:else if tab === 'related'}
						<RelatedPanel {t} {tech} ctx={ctx.data ?? null} focus={relatedFocus} onpatch={patch} onchange={reload} />
					{:else if tab === 'approvals' && tech}
						<ApprovalsPanel ticketId={t.id} clientId={t.client_id} onchange={reload} />
					{:else if tab === 'activity'}
						<ActivityLog {t} />
					{/if}
				</div>
			{/if}

			<!-- Right: properties (a tab on phones). -->
			{#if width !== 'narrow' || tab === 'details'}
				<aside class="min-w-0 space-y-4" aria-label="Ticket details">
					<PropertiesPanel {t} {meta} {tech} onpatch={patch} onchange={() => res.reload()} />
					<SlaPanel {t} />
					<AttachmentsPanel {t} />
				</aside>
			{/if}
		</div>

		{#if merging}<MergeModal {t} onclose={() => (merging = false)} />{/if}
		{#if splitting}<SplitModal {t} onclose={() => (splitting = false)} />{/if}
		{#if projecting}<ProjectTaskModal {t} onclose={() => (projecting = false)} ondone={reload} />{/if}
		{#if recurring}<RecurringModal from={t} onclose={() => (recurring = false)} />{/if}
		<CascadePrompt />
	{/snippet}
</Async>
