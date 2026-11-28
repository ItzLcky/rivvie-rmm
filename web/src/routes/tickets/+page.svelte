<script lang="ts">
	import { beforeNavigate, goto } from '$app/navigation';
	import { page } from '$app/state';
	import { ChevronDown, ChevronRight, Download, Gauge, LifeBuoy, List, Plus, Repeat, Search, UserCheck } from '@lucide/svelte';
	import { untrack } from 'svelte';
	import { api } from '#lib/api.js';
	import { num, plural } from '#lib/format.js';
	import { liveReload } from '#lib/live.svelte.js';
	import { inBatches, paged } from '#lib/paged.svelte.js';
	import { prefs, setPref } from '#lib/prefs.svelte.js';
	import { resource } from '#lib/resource.svelte.js';
	import { clientId, currentClient, withClient } from '#lib/scope.svelte.js';
	import { allowedStatuses } from '#lib/servicedesk/rules.js';
	import { categories, priorities, ticketMeta, ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import type { SavedViewDefault, TicketGroup, TicketSavedView, TicketViewCounts } from '#lib/servicedesk/types.js';
	import { activeFilterCount, builtinViews, exportCsv, groupings, listParams, withStatusGate } from '#lib/servicedesk/views.svelte.js';
	import { LIST_QUERY_KEY } from '#lib/servicedesk/workspace.svelte.js';
	import { can, session } from '#lib/session.svelte.js';
	import { attempt, toast } from '#lib/toast.svelte.js';
	import type { CustomField, Page, StatusCategory, Ticket, TicketMeta } from '#lib/types.js';
	import { param, qs, setParams, sortState } from '#lib/url.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import type { Section } from '#lib/ui/DataTable.svelte';
	import Drawer from '#lib/ui/Drawer.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import ErrorState from '#lib/ui/ErrorState.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Menu, { type MenuItem } from '#lib/ui/Menu.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import Segmented from '#lib/ui/Segmented.svelte';
	import Select from '#lib/ui/Select.svelte';
	import NewTicket from '#lib/components/ticket/NewTicket.svelte';
	import QuickPick from '#lib/components/ticket/QuickPick.svelte';
	import ResolutionPrompt from '#lib/components/ticket/ResolutionPrompt.svelte';
	import TicketBulkDialog, { type BulkMode } from '#lib/components/ticket/TicketBulkDialog.svelte';
	import TicketColumns from '#lib/components/ticket/TicketColumns.svelte';
	import TicketFilterBar from '#lib/components/ticket/TicketFilterBar.svelte';
	import TicketKanban from '#lib/components/ticket/TicketKanban.svelte';
	import TicketPeek from '#lib/components/ticket/TicketPeek.svelte';
	import TicketTable, { ticketColumns, ticketDefaultHidden } from '#lib/components/ticket/TicketTable.svelte';
	import TicketViewsRail from '#lib/components/ticket/TicketViewsRail.svelte';

	const sort = sortState('updated', 'desc');
	let q = $state(param('q'));
	$effect(() => {
		const v = q;
		const t = setTimeout(() => setParams({ q: v.trim() || null }), 250);
		return () => clearTimeout(t);
	});

	const scoped = $derived(currentClient());
	const allClients = $derived(session.user?.client_ids === null);
	let meta = $state<TicketMeta | null>(null);
	$effect(() => {
		ticketMeta().then((m) => (meta = m));
	});
	const inTeam = $derived(!!meta?.teams?.some((t) => t.member_ids.includes(session.user?.id ?? '')));
	const views = $derived(
		builtinViews.filter((v) => (v.only === 'technician' ? can('technician') : v.only === 'team' ? inTeam : v.only === 'all_clients' ? allClients && !scoped : true))
	);
	const view = $derived(builtinViews.some((v) => v.value === param('view')) ? param('view') : 'open');

	const counts = resource(() => api.get<TicketViewCounts>(`/tickets/summary${qs({ client_id: clientId() })}`));
	liveReload(() => counts.reload(), (e) => e.type === 'ticket', { debounceMs: 1500, pollMs: 60000 });
	const saved = resource(() => api.get<TicketSavedView[]>('/saved-views?page=tickets'));
	const fields = resource(() => api.get<CustomField[]>('/custom-fields?entity=ticket').catch(() => [] as CustomField[]));
	const ticketFields = $derived((fields.data ?? []).filter((f) => f.entity === ('ticket' as never)));

	// A bare /tickets opens on the user's default view, if they chose one.
	$effect(() => {
		if (untrack(() => page.url.search) !== '') return;
		api.get<SavedViewDefault>('/saved-views/default?page=tickets').then((d) => {
			if (page.url.search !== '') return;
			if (d.view) {
				if (d.view.hidden_columns) setPref('columns', { ...prefs.columns, tickets: d.view.hidden_columns, ...(d.view.column_order ? { 'tickets:order': d.view.column_order } : {}) });
				if (d.view.query) goto(`/tickets?${d.view.query}`, { replace: true });
			} else if (d.builtin && d.builtin !== 'open') goto(`/tickets?view=${d.builtin}`, { replace: true });
		}, () => {});
	});

	const params = $derived(listParams());
	const group = $derived(param('group'));
	const boards = $derived(param('board').split(',').filter(Boolean));
	const oneBoard = $derived(boards.length === 1 ? boards[0] : null);
	const layout = $derived(param('layout') === 'board' && oneBoard ? 'board' : 'list');

	const list = paged<Ticket>(() => `/tickets${qs({ ...params, sort: sort.key, dir: sort.dir })}`);
	// Opening a ticket from here (a row, a card, the peek, Enter) keeps this list for the ticket
	// page's previous / next arrows.
	beforeNavigate(({ to }) => {
		if (!to || !/^\/tickets\/[0-9a-f-]{36}$/.test(to.url.pathname)) return;
		try {
			sessionStorage.setItem(LIST_QUERY_KEY, qs({ ...params, sort: sort.key, dir: sort.dir }).replace(/^\?/, ''));
		} catch {
			// No storage (a private window): no arrows.
		}
	});
	liveReload(() => list.reload(), (e) => e.type === 'ticket', { debounceMs: 1000 });

	// Grouped: the groups with their totals, and each open group's rows, paged on their own.
	const groups = resource(() => (group ? api.get<TicketGroup[]>(`/tickets/groups${qs({ ...params, group })}`) : Promise.resolve([] as TicketGroup[])));
	liveReload(() => group && groups.reload(), (e) => e.type === 'ticket', { debounceMs: 1000 });
	let groupRows = $state<Record<string, { rows: Ticket[]; next: string | null; loading: boolean }>>({});
	let collapsed = $state(new Set<string>());
	const GROUP_PAGE = 25;
	async function loadGroup(value: string, more = false) {
		const cur = groupRows[value];
		groupRows[value] = { rows: more ? (cur?.rows ?? []) : (cur?.rows ?? []), next: cur?.next ?? null, loading: true };
		try {
			const r = await api.get<Page<Ticket>>(
				`/tickets${qs({ ...params, group, group_value: value, sort: sort.key, dir: sort.dir, limit: GROUP_PAGE, after: more ? cur?.next : undefined })}`
			);
			groupRows[value] = { rows: more ? [...(cur?.rows ?? []), ...r.items] : r.items, next: r.next, loading: false };
		} catch (e) {
			groupRows[value] = { rows: cur?.rows ?? [], next: cur?.next ?? null, loading: false };
			toast.error(e);
		}
	}
	$effect(() => {
		const gs = groups.data;
		void params;
		void sort.key;
		void sort.dir;
		untrack(() => {
			groupRows = {};
			(gs ?? []).forEach((g, i) => {
				if (i < 8 && !collapsed.has(g.value)) loadGroup(g.value);
			});
		});
	});
	function toggleGroup(value: string) {
		const s = new Set(collapsed);
		if (s.has(value)) {
			s.delete(value);
			if (!groupRows[value]) loadGroup(value);
		} else s.add(value);
		collapsed = s;
	}
	const sections = $derived.by<Section<Ticket>[] | undefined>(() => {
		if (!group) return undefined;
		return (groups.data ?? []).map((g) => {
			const open = !collapsed.has(g.value) && !!groupRows[g.value];
			const state = groupRows[g.value];
			return {
				key: g.value,
				header: groupHeader,
				rows: open ? (state?.rows ?? []) : [],
				footer: open && state?.next ? groupMore : undefined
			};
		});
	});
	const shownRows = $derived(sections ? sections.flatMap((s) => s.rows) : list.rows);
	function reloadAll() {
		list.reload();
		counts.reload();
		if (group) groups.reload();
	}

	let creating = $state(false);
	let selected = $state(new Set<string>());
	// Selected rows (not only ids) across pages, for merging.
	const picked = new Map<string, Ticket>();
	$effect(() => {
		for (const t of shownRows) if (selected.has(t.id)) picked.set(t.id, t);
		for (const id of [...picked.keys()]) if (!selected.has(id)) picked.delete(id);
	});
	const filtered = $derived(!!param('q') || activeFilterCount() > 0);

	async function applyBulk(patch: { status_category?: StatusCategory; priority?: number; assignee_id?: string | null }, done: string) {
		const ids = [...selected];
		// The bulk endpoint takes 500 at a time.
		if (await attempt(() => inBatches(ids, 500, (slice) => api.post('/tickets/bulk', { ids: slice, ...patch })), done)) {
			selected = new Set();
			reloadAll();
		}
	}
	let bulkMode = $state<BulkMode | null>(null);
	const bulkMore = $derived<MenuItem[]>([
		{ label: 'Move to a board…', onSelect: () => (bulkMode = 'board') },
		{ label: 'Set the team…', onSelect: () => (bulkMode = 'team') },
		{ label: 'Set the category…', onSelect: () => (bulkMode = 'category') },
		{ label: 'Tags…', onSelect: () => (bulkMode = 'tags') },
		{ label: 'Resources…', onSelect: () => (bulkMode = 'resources') },
		{ label: 'Snooze…', onSelect: () => (bulkMode = 'snooze') },
		{ separator: true },
		{ label: 'Make children of…', onSelect: () => (bulkMode = 'parent') },
		{ label: 'Merge into one…', onSelect: () => (bulkMode = 'merge') },
		{ label: 'Reply to each…', onSelect: () => (bulkMode = 'reply') },
		{ label: 'Close with a resolution…', onSelect: () => (bulkMode = 'resolve') },
		{ separator: true },
		{ label: 'Export as CSV', icon: Download, onSelect: () => attempt(() => exportCsv({ ids: [...selected] })) }
	]);

	// In-place edits; a status that needs a resolution asks for it.
	async function change(t: Ticket, patch: Record<string, unknown>) {
		const run = () => api.patch(`/tickets/${t.id}`, patch);
		const ok = patch.status_id ? await withStatusGate(t, run) : await attempt(run);
		if (ok) reloadAll();
	}

	// The peek: beside the list on wide screens, a drawer otherwise.
	let peekId = $state<string | null>(null);
	let replyFocus = $state(0);
	let wide = $state(false);
	$effect(() => {
		const m = window.matchMedia('(min-width: 80rem)');
		wide = m.matches;
		const on = () => (wide = m.matches);
		m.addEventListener('change', on);
		return () => m.removeEventListener('change', on);
	});
	let cursor = $state(-1);
	$effect(() => {
		// The peek follows the j/k cursor once it's open.
		const t = shownRows[cursor];
		if (t && untrack(() => peekId) && untrack(() => peekId) !== t.id) peekId = t.id;
	});

	// Keys on the cursor's row (j/k/x/Enter are the table's).
	let picking = $state<{ kind: 'status' | 'priority'; t: Ticket } | null>(null);
	function rowKey(e: KeyboardEvent, t: Ticket): boolean {
		if (e.ctrlKey || e.metaKey || e.altKey) return false;
		if (e.key === ' ') peekId = peekId === t.id ? null : t.id;
		else if (e.key === 'r') {
			peekId = t.id;
			replyFocus++;
		} else if (!can('technician')) return false;
		else if (e.key === 'a') change(t, { assignee_id: session.user!.id });
		else if (e.key === 's') picking = { kind: 'status', t };
		else if (e.key === 'p') picking = { kind: 'priority', t };
		else return false;
		return true;
	}
	const pickOptions = $derived(
		!picking ? [] : picking.kind === 'priority' ? priorities.map((p) => ({ value: String(p.value), label: p.label })) : allowedStatuses(meta?.workflow, picking.t.board_id, picking.t.status_id, meta?.boards.find((b) => b.id === picking!.t.board_id)?.statuses ?? [], can('admin')).map((s) => ({ value: s.id, label: s.name }))
	);
	function pick(v: string) {
		const p = picking!;
		picking = null;
		change(p.t, p.kind === 'priority' ? { priority: Number(v) } : { status_id: v });
	}

	// g then a number opens that built-in view.
	let pendingG = false;
	let gTimer: ReturnType<typeof setTimeout> | undefined;
	function onkeydown(e: KeyboardEvent) {
		const t = e.target as HTMLElement;
		if (e.ctrlKey || e.metaKey || e.altKey || t.closest('input, textarea, select, [contenteditable=true]') || document.querySelector('[role=dialog], [role=menu]')) return;
		if (pendingG) {
			pendingG = false;
			clearTimeout(gTimer);
			if (/^[0-9]$/.test(e.key)) {
				const v = views[(Number(e.key) + 9) % 10];
				if (v) {
					e.preventDefault();
					setParams({ view: v.value === 'open' ? null : v.value });
				}
			}
			return;
		}
		if (e.key === 'g') {
			pendingG = true;
			gTimer = setTimeout(() => (pendingG = false), 1200);
		}
	}

	const countLabel = $derived(
		layout === 'board' ? null : group ? `${num((groups.data ?? []).reduce((n, g) => n + g.count, 0))}` : list.data ? `${num(list.data.total)}${list.data.total_exact ? '' : '+'}` : null
	);
</script>

<svelte:window {onkeydown} />

<PageHeader
	title="Tickets"
	count={countLabel}
	description={scoped ? `${scoped.name}'s tickets.` : 'Requests from clients by email and the dashboard, and tickets opened by alert policies.'}
	menu={can('technician') ? [{ label: 'Export the list as CSV', icon: Download, onSelect: () => attempt(() => exportCsv({ query: qs({ ...params, sort: sort.key, dir: sort.dir }) })) }] : undefined}
>
	{#snippet actions()}{#if can('technician')}<span class="hidden sm:inline-flex"><Button variant="secondary" icon={Gauge} href={withClient('/tickets/dashboard')}>Dashboard</Button></span><Button variant="secondary" icon={Repeat} href="/tickets/recurring">Recurring</Button><Button variant="primary" icon={Plus} onclick={() => (creating = true)}>New ticket</Button>{/if}{/snippet}
</PageHeader>

{#snippet groupHeader(value: string)}
	{@const g = (groups.data ?? []).find((x) => x.value === value)!}
	{@const open = !collapsed.has(value) && !!groupRows[value]}
	<button class="hover:text-fg text-muted inline-flex items-center gap-1.5 text-xs font-semibold" aria-expanded={open} onclick={() => toggleGroup(g.value)}>
		{#if open}<ChevronDown class="size-3.5" />{:else}<ChevronRight class="size-3.5" />{/if}<span class="text-fg">{g.label}</span><span class="tabular">{num(g.count)}</span>
	</button>
{/snippet}
{#snippet groupMore(value: string)}
	<Button size="sm" variant="ghost" loading={groupRows[value]?.loading} onclick={() => loadGroup(value, true)}>Show more</Button>
{/snippet}

<div class="lg:flex lg:items-start lg:gap-4">
	<TicketViewsRail views={views} counts={counts.data} boards={meta?.boards ?? []} saved={saved.data ?? []} onsaved={() => saved.reload()} columnTable="tickets" defaultHidden={ticketDefaultHidden} />

	<div class="min-w-0 flex-1">
		<div class="card mb-3 flex flex-wrap items-center gap-2 px-3 py-2.5">
			<Input icon={Search} data-search placeholder="Number, subject or text…" aria-label="Search tickets" class="min-w-0 flex-1 sm:w-64 sm:flex-none" bind:value={q} />
			<div class="order-last w-full sm:order-none sm:w-auto sm:flex-1"><TicketFilterBar {meta} fields={ticketFields} scoped={!!scoped} /></div>
			<div class="ml-auto flex items-center gap-2">
				{#if layout === 'list'}
					<Select aria-label="Group by" class="w-auto" value={group} onchange={(e) => setParams({ group: e.currentTarget.value })} options={groupings.map((g) => ({ value: g.value, label: g.value ? `Group: ${g.label}` : g.label }))} />
				{/if}
				{#if oneBoard}
					<Segmented label="Layout" value={layout} onchange={(v) => setParams({ layout: v === 'board' ? 'board' : null })} options={[{ value: 'list', label: 'List' }, { value: 'board', label: 'Board' }]} />
				{/if}
				{#if layout === 'list'}<TicketColumns table="tickets" columns={[...ticketColumns, ...ticketFields.map((f) => ({ id: `cf_${f.id}`, label: f.label }))]} defaultHidden={ticketDefaultHidden} />{/if}
			</div>
		</div>

		{#if layout === 'board' && oneBoard}
			<TicketKanban boardId={oneBoard} query={qs({ ...params, board_id: undefined }).slice(1)} current={peekId} onpeek={(t) => (peekId = t.id)} />
		{:else if list.error && !list.data}
			<div class="card"><ErrorState error={list.error} onretry={() => list.reload()} /></div>
		{:else}
			<TicketTable
				id="tickets"
				caption="Tickets"
				{list}
				{sort}
				chrome={false}
				hide={scoped ? ['client'] : []}
				order={prefs.columns?.['tickets:order']}
				fields={ticketFields}
				edit={can('technician') && meta ? { meta, change } : undefined}
				{sections}
				pagination={!group}
				bind:cursor
				current={peekId}
				onrowclick={(t) => (peekId = t.id)}
				onrowkey={rowKey}
				bind:selected={() => (can('technician') ? selected : undefined), (v) => (selected = v ?? new Set())}
				matching={!group && list.data ? { total: list.data.total, exact: list.data.total_exact, select: async () => (await list.all()).map((t) => t.id) } : undefined}
			>
				{#snippet bulk(n)}
					<Button size="sm" icon={UserCheck} onclick={() => applyBulk({ assignee_id: session.user!.id }, `Assigned ${n} to you.`)}>Assign to me</Button>
					<Menu label="Set status" align="start" items={categories.map((c) => ({ label: c.label, onSelect: () => applyBulk({ status_category: c.value }, `Moved ${n} to ${c.label}.`) }))}>
						{#snippet trigger(props)}<Button {...props} size="sm" iconRight={ChevronDown}>Set status</Button>{/snippet}
					</Menu>
					<Menu label="Set priority" align="start" items={priorities.map((p) => ({ label: p.label, onSelect: () => applyBulk({ priority: p.value }, `Set ${n} to ${p.short}.`) }))}>
						{#snippet trigger(props)}<Button {...props} size="sm" iconRight={ChevronDown}>Set priority</Button>{/snippet}
					</Menu>
					<Menu label="More bulk actions" align="start" items={bulkMore}>
						{#snippet trigger(props)}<Button {...props} size="sm" iconRight={ChevronDown}>More</Button>{/snippet}
					</Menu>
				{/snippet}
				{#snippet empty()}
					{#if filtered || view !== 'open'}
						<EmptyState compact title="No tickets match" />
					{:else}
						<EmptyState icon={LifeBuoy} title="No open tickets" description="Open one here, set up a support mailbox under Company settings → Service desk, or let an alert policy file tickets.">
							{#snippet action()}{#if can('technician')}<Button variant="primary" icon={Plus} onclick={() => (creating = true)}>New ticket</Button>{/if}{/snippet}
						</EmptyState>
					{/if}
				{/snippet}
			</TicketTable>
			{#if layout === 'list'}<p class="text-muted mt-2 hidden text-xs sm:block"><List class="inline size-3.5" /> Click a row or press Space to preview it; <kbd class="kbd">?</kbd> lists the keys.</p>{/if}
		{/if}
	</div>

	{#if peekId && wide}
		<aside class="sticky top-4 h-[calc(100dvh-6rem)] w-96 shrink-0">
			{#key peekId}<TicketPeek id={peekId} {replyFocus} onclose={() => (peekId = null)} onchanged={reloadAll} />{/key}
		</aside>
	{/if}
</div>

{#if peekId && !wide}
	<Drawer open title="Ticket preview" side="right" width="w-[28rem]" onclose={() => (peekId = null)}>
		{#key peekId}<TicketPeek id={peekId} {replyFocus} onclose={() => (peekId = null)} onchanged={reloadAll} />{/key}
	</Drawer>
{/if}

{#if picking}
	<QuickPick
		title="{picking.kind === 'status' ? 'Status' : 'Priority'} of {ticketNumber(picking.t.number)}"
		options={pickOptions}
		current={picking.kind === 'status' ? picking.t.status_id : String(picking.t.priority)}
		onpick={pick}
		onclose={() => (picking = null)}
	/>
{/if}
{#if bulkMode && meta}
	<TicketBulkDialog mode={bulkMode} ids={[...selected]} known={[...picked.values()]} {meta} onclose={() => (bulkMode = null)} ondone={() => ((selected = new Set()), reloadAll())} />
{/if}
<ResolutionPrompt />
{#if creating}<NewTicket onclose={() => (creating = false)} initial={{ clientId: clientId() || undefined }} />{/if}
<span class="sr-only" aria-live="polite">{selected.size ? plural(selected.size, 'ticket') + ' selected' : ''}</span>
