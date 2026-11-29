<script lang="ts" module>
	/** Columns the Tickets page offers, in their default order (the chooser lists these). */
	export const ticketColumns: { id: string; label: string; hideable?: boolean }[] = [
		{ id: 'number', label: 'No.' },
		{ id: 'subject', label: 'Subject', hideable: false },
		{ id: 'priority', label: 'Priority' },
		{ id: 'status', label: 'Status' },
		{ id: 'sla', label: 'SLA' },
		{ id: 'client', label: 'Client' },
		{ id: 'site', label: 'Site' },
		{ id: 'contact', label: 'Contact' },
		{ id: 'board', label: 'Board' },
		{ id: 'type', label: 'Type' },
		{ id: 'category', label: 'Category' },
		{ id: 'source', label: 'Source' },
		{ id: 'team', label: 'Team' },
		{ id: 'assignee', label: 'Owner' },
		{ id: 'resources', label: 'Resources' },
		{ id: 'tags', label: 'Tags' },
		{ id: 'due', label: 'Due' },
		{ id: 'follow_up', label: 'Follow-up' },
		{ id: 'time', label: 'Time' },
		{ id: 'last_reply', label: 'Last reply' },
		{ id: 'csat', label: 'Satisfaction' },
		{ id: 'age', label: 'Age' },
		{ id: 'created', label: 'Opened' },
		{ id: 'updated', label: 'Updated' }
	];
	/** Shown until the user picks: what the list always showed. */
	export const ticketDefaultHidden = ['board', 'team', 'created', 'client', 'site', 'contact', 'type', 'category', 'source', 'resources', 'tags', 'due', 'follow_up', 'time', 'last_reply', 'csat', 'age'];
</script>

<script lang="ts">
	import { createRawSnippet, type Snippet } from 'svelte';
	import { ChevronDown, Network, Paperclip, Star } from '@lucide/svelte';
	import { ago, cx, datetime } from '#lib/format.js';
	import { allowedStatuses } from '#lib/servicedesk/rules.js';
	import { priorities, ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { can } from '#lib/session.svelte.js';
	import type { ListTicket } from '#lib/servicedesk/types.js';
	import type { CustomField, Page, Ticket, TicketMeta } from '#lib/types.js';
	import DataTable, { type Column, type Section } from '#lib/ui/DataTable.svelte';
	import Menu from '#lib/ui/Menu.svelte';
	import Pagination from '#lib/ui/Pagination.svelte';
	import TagChip from '#lib/components/tags/TagChip.svelte';
	import PriorityBadge from './PriorityBadge.svelte';
	import TicketStatus from './TicketStatus.svelte';
	import SlaBadge from './SlaBadge.svelte';

	/** A paged ticket list: the Tickets page, and the Tickets tabs of clients, contacts and agents. */
	let {
		id,
		caption,
		list,
		sort,
		selected = $bindable(),
		hide = [],
		toolbar,
		filters,
		activeFilters = 0,
		bulk,
		matching,
		empty,
		order,
		fields = [],
		edit,
		sections,
		chrome = true,
		cursor = $bindable(-1),
		onrowclick,
		onrowkey,
		current,
		pagination = true
	}: {
		id: string;
		caption: string;
		list: {
			readonly data: Page<Ticket> | undefined;
			readonly rows: Ticket[];
			readonly loading: boolean;
			readonly busy: boolean;
			readonly pageSize: number;
			next(): void;
			prev(): void;
			first(): void;
			setPageSize(n: number): void;
		};
		sort: { key: string; dir: 'asc' | 'desc'; toggle: (key: string) => void };
		selected?: Set<string>;
		/** Columns that say the same thing on every row here (the client on a client's page). */
		hide?: ('client' | 'assignee')[];
		toolbar?: Snippet;
		filters?: Snippet;
		activeFilters?: number;
		bulk?: Snippet<[number]>;
		matching?: { total: number; exact: boolean; select: () => Promise<string[]> };
		empty?: Snippet;
		/** Column ids in the order to show them (others follow). */
		order?: string[];
		/** Ticket custom fields, offered as columns. */
		fields?: CustomField[];
		/** Status, priority and owner change in place. */
		edit?: { meta: TicketMeta; change: (t: Ticket, patch: Record<string, unknown>) => void };
		sections?: Section<Ticket>[];
		chrome?: boolean;
		cursor?: number;
		onrowclick?: (t: Ticket, e: MouseEvent) => void;
		onrowkey?: (e: KeyboardEvent, t: Ticket) => boolean;
		/** The row open in the peek. */
		current?: string | null;
		pagination?: boolean;
	} = $props();

	const lt = (t: Ticket) => t as ListTicket;
	const hm = (mins: number) => (mins >= 60 ? `${Math.floor(mins / 60)}h${mins % 60 ? ` ${mins % 60}m` : ''}` : `${mins}m`);
	const fieldValue = (t: Ticket, f: CustomField) => {
		const v = lt(t).field_values?.[f.id];
		return v === undefined || v === null ? '' : typeof v === 'boolean' ? (v ? 'Yes' : 'No') : String(v);
	};
	const statusesOf = (t: Ticket) => allowedStatuses(edit?.meta.workflow, t.board_id, t.status_id, edit?.meta.boards.find((b) => b.id === t.board_id)?.statuses ?? [], can('admin'));
	const owners = (t: Ticket) => (edit?.meta.technicians ?? []).filter((u) => u.client_ids === null || (t.client_id !== null && u.client_ids.includes(t.client_id)));

	const base: Column<Ticket>[] = $derived([
		{ id: 'number', label: 'No.', sort: 'number', cell: numberCell, class: 'w-24', from: 'sm' },
		{ id: 'subject', label: 'Subject', sort: 'subject', cell: subjectCell, hideable: false },
		{ id: 'priority', label: 'Priority', sort: 'priority', cell: priorityCell, class: 'w-20' },
		{ id: 'status', label: 'Status', sort: 'status', cell: statusCell, from: 'sm' },
		{ id: 'sla', label: 'SLA', sort: 'due', cell: slaCell, from: 'md' },
		...(hide.includes('client') ? [] : [{ id: 'client', label: 'Client', sort: 'client', cell: clientCell, from: 'lg', defaultHidden: true } as Column<Ticket>]),
		{ id: 'site', label: 'Site', cell: siteCell, from: 'lg', defaultHidden: true },
		{ id: 'contact', label: 'Contact', sort: 'contact', cell: contactCell, from: 'lg', defaultHidden: true },
		{ id: 'board', label: 'Board', sort: 'board', cell: boardCell, from: 'xl', defaultHidden: true },
		{ id: 'type', label: 'Type', sort: 'type', cell: typeCell, from: 'lg', defaultHidden: true },
		{ id: 'category', label: 'Category', sort: 'category', cell: categoryCell, from: 'lg', defaultHidden: true },
		{ id: 'source', label: 'Source', sort: 'source', cell: sourceCell, from: 'lg', defaultHidden: true },
		{ id: 'team', label: 'Team', sort: 'team', cell: teamCell, from: 'xl', defaultHidden: true },
		...(hide.includes('assignee') ? [] : [{ id: 'assignee', label: 'Assignee', sort: 'assignee', cell: assigneeCell, from: 'md' } as Column<Ticket>]),
		{ id: 'resources', label: 'Resources', cell: resourcesCell, from: 'lg', defaultHidden: true },
		{ id: 'tags', label: 'Tags', cell: tagsCell, from: 'md', defaultHidden: true },
		{ id: 'due', label: 'Due', sort: 'due_date', cell: dueCell, from: 'md', defaultHidden: true },
		{ id: 'follow_up', label: 'Follow-up', sort: 'follow_up', cell: followCell, from: 'lg', defaultHidden: true },
		{ id: 'time', label: 'Time', sort: 'logged', cell: timeCell, align: 'right', from: 'lg', defaultHidden: true },
		{ id: 'last_reply', label: 'Last reply', cell: lastReplyCell, from: 'lg', defaultHidden: true },
		{ id: 'csat', label: 'Satisfaction', cell: csatCell, from: 'lg', defaultHidden: true },
		{ id: 'age', label: 'Age', sort: 'created', cell: ageCell, from: 'lg', defaultHidden: true },
		{ id: 'created', label: 'Opened', sort: 'created', cell: createdCell, from: 'lg', defaultHidden: true },
		{ id: 'updated', label: 'Updated', sort: 'updated', cell: updatedCell, from: 'sm' },
		...fields.map((f) => ({ id: `cf_${f.id}`, label: f.label, cell: fieldCell(f), from: 'lg', defaultHidden: true }) as Column<Ticket>)
	]);
	const columns = $derived.by(() => {
		if (!order?.length) return base;
		const at = (c: Column<Ticket>) => {
			const i = order.indexOf(c.id);
			return i < 0 ? order.length + base.indexOf(c) : i;
		};
		return [...base].sort((a, b) => at(a) - at(b));
	});

	// Custom field cells are made per field: text only, escaped.
	const esc = (s: string) => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
	function fieldCell(f: CustomField): Snippet<[Ticket]> {
		return createRawSnippet((t: () => Ticket) => ({ render: () => `<span class="text-muted">${esc(fieldValue(t(), f) || '–')}</span>` }));
	}
</script>

{#snippet numberCell(t: Ticket)}<span class="text-muted font-mono text-xs whitespace-nowrap">{ticketNumber(t.number)}</span>{/snippet}
{#snippet subjectCell(t: Ticket)}
	{@const x = lt(t)}
	<span class="inline-flex max-w-full items-center gap-1.5">
		{#if x.unread}<span class="bg-accent size-2 shrink-0 rounded-full" title="The client wrote since the owner last looked"><span class="sr-only">Unread:</span></span>{/if}
		<a class={cx('hover:text-accent', x.unread ? 'font-semibold' : 'font-medium')} href="/tickets/{t.id}">{t.subject}</a>
		{#if t.contact_vip}<Star class="text-warning size-3.5 shrink-0" aria-label="VIP contact" />{/if}
		{#if x.has_attachments}<Paperclip class="text-muted size-3.5 shrink-0" aria-label="Has attachments" />{/if}
		{#if t.child_count}<span class="text-muted inline-flex shrink-0 items-center gap-0.5 text-xs" title="{t.open_children} of {t.child_count} child tickets open"><Network class="size-3.5" aria-hidden="true" /><span class="sr-only">Child tickets:</span>{t.child_count}</span>{/if}
	</span>
	<div class="text-muted max-w-lg truncate text-xs">
		{[
			...(hide.includes('client') ? [] : [t.client_name ?? 'Triage']),
			t.contact_name ?? (t.requester_name || t.requester_email),
			t.merged_into_number ? `merged into ${ticketNumber(t.merged_into_number)}` : ''
		]
			.filter(Boolean)
			.join(' · ')}<span class="sm:hidden">{` · ${ticketNumber(t.number)} · ${t.status_name}`}</span>
	</div>
{/snippet}
{#snippet priorityCell(t: Ticket)}
	{#if edit}
		<Menu label="Priority of {ticketNumber(t.number)}" align="start" items={priorities.map((p) => ({ label: p.label, hint: p.value === t.priority ? 'current' : undefined, onSelect: () => edit.change(t, { priority: p.value }) }))}>
			{#snippet trigger(props)}<button {...props} class="hover:bg-hover -mx-1 inline-flex items-center gap-0.5 rounded px-1"><PriorityBadge priority={t.priority} /><span class="sr-only">, change</span><ChevronDown class="text-subtle size-3" /></button>{/snippet}
		</Menu>
	{:else}<PriorityBadge priority={t.priority} />{/if}
{/snippet}
{#snippet statusCell(t: Ticket)}
	{#if edit && !t.merged_into}
		<Menu label="Status of {ticketNumber(t.number)}" align="start" items={statusesOf(t).map((s) => ({ label: s.name, hint: s.id === t.status_id ? 'current' : undefined, onSelect: () => edit.change(t, { status_id: s.id }) }))}>
			{#snippet trigger(props)}<button {...props} class="hover:bg-hover -mx-1 inline-flex items-center gap-0.5 rounded px-1"><TicketStatus name={t.status_name} category={t.status_category} /><span class="sr-only">, change</span><ChevronDown class="text-subtle size-3" /></button>{/snippet}
		</Menu>
	{:else}<TicketStatus name={t.status_name} category={t.status_category} />{/if}
{/snippet}
{#snippet slaCell(t: Ticket)}<SlaBadge ticket={t} />{/snippet}
{#snippet clientCell(t: Ticket)}<span class="text-muted whitespace-nowrap">{t.client_name ?? 'Triage'}</span>{/snippet}
{#snippet siteCell(t: Ticket)}<span class="text-muted whitespace-nowrap">{t.site_name ?? '–'}</span>{/snippet}
{#snippet contactCell(t: Ticket)}<span class="text-muted whitespace-nowrap">{t.contact_name ?? (t.requester_name || t.requester_email || '–')}</span>{/snippet}
{#snippet typeCell(t: Ticket)}<span class="text-muted whitespace-nowrap">{t.type_name ?? '–'}</span>{/snippet}
{#snippet categoryCell(t: Ticket)}<span class="text-muted whitespace-nowrap">{t.category_name ?? '–'}</span>{/snippet}
{#snippet sourceCell(t: Ticket)}<span class="text-muted whitespace-nowrap capitalize">{t.source}</span>{/snippet}
{#snippet teamCell(t: Ticket)}<span class="text-muted">{t.team_name ?? '–'}</span>{/snippet}
{#snippet boardCell(t: Ticket)}<span class="text-muted">{t.board_name}</span>{/snippet}
{#snippet assigneeCell(t: Ticket)}
	{#if edit}
		<Menu
			label="Owner of {ticketNumber(t.number)}"
			align="start"
			items={[{ label: 'Unassigned', onSelect: () => edit.change(t, { assignee_id: null }) }, ...owners(t).map((u) => ({ label: u.name, hint: u.id === t.assignee_id ? 'current' : undefined, onSelect: () => edit.change(t, { assignee_id: u.id }) }))]}
		>
			{#snippet trigger(props)}<button {...props} class="hover:bg-hover -mx-1 inline-flex items-center gap-0.5 rounded px-1 whitespace-nowrap">{#if t.assignee_name}{t.assignee_name}{:else}<span class="text-muted">Unassigned</span>{/if}<span class="sr-only">, change owner</span><ChevronDown class="text-subtle size-3" /></button>{/snippet}
		</Menu>
	{:else if t.assignee_name}{t.assignee_name}{:else}<span class="text-muted">Unassigned</span>{/if}
{/snippet}
{#snippet resourcesCell(t: Ticket)}<span class="text-muted">{t.resources?.map((r) => r.name).join(', ') || '–'}</span>{/snippet}
{#snippet tagsCell(t: Ticket)}
	<span class="flex flex-wrap gap-1">{#each lt(t).tags ?? [] as g (g.id)}<TagChip name={g.name} color={g.color as never} />{:else}<span class="text-muted" aria-label="no tags">–</span>{/each}</span>
{/snippet}
{#snippet dueCell(t: Ticket)}
	{#if t.due_at}<span class={cx('whitespace-nowrap', Date.parse(t.due_at) < Date.now() && !['resolved', 'closed'].includes(t.status_category) ? 'text-danger' : 'text-muted')} title={datetime(t.due_at)}>{ago(t.due_at)}</span>{:else}<span class="text-muted">–</span>{/if}
{/snippet}
{#snippet followCell(t: Ticket)}{#if t.follow_up_at}<span class="text-muted whitespace-nowrap" title={datetime(t.follow_up_at)}>{ago(t.follow_up_at)}</span>{:else}<span class="text-muted">–</span>{/if}{/snippet}
{#snippet timeCell(t: Ticket)}
	<span class={cx('whitespace-nowrap', t.estimated_minutes && t.minutes_logged > t.estimated_minutes ? 'text-danger' : 'text-muted')}>{hm(t.minutes_logged ?? 0)}{#if t.estimated_minutes} / {hm(t.estimated_minutes)}{/if}</span>
{/snippet}
{#snippet lastReplyCell(t: Ticket)}
	{@const x = lt(t)}
	{#if x.last_reply_by}<span class="text-muted whitespace-nowrap" title={datetime(x.last_reply_at)}>{x.last_reply_by === 'client' ? 'Client' : 'Us'} · {ago(x.last_reply_at)}</span>{:else}<span class="text-muted">–</span>{/if}
{/snippet}
{#snippet csatCell(t: Ticket)}<span class="text-muted">{t.csat_rating === 'good' ? 'Good' : t.csat_rating === 'bad' ? 'Bad' : '–'}</span>{/snippet}
{#snippet ageCell(t: Ticket)}<span class="text-muted whitespace-nowrap" title={datetime(t.created_at)}>{ago(t.created_at).replace(/ ago$/, '')}</span>{/snippet}
{#snippet updatedCell(t: Ticket)}<span class="text-muted whitespace-nowrap" title={datetime(t.updated_at)}>{ago(t.updated_at)}</span>{/snippet}
{#snippet createdCell(t: Ticket)}<span class="text-muted whitespace-nowrap" title={datetime(t.created_at)}>{ago(t.created_at)}</span>{/snippet}

<DataTable
	{id}
	{caption}
	rows={list.rows}
	key={(t) => t.id}
	loading={list.loading}
	busy={list.busy}
	{sort}
	bind:selected
	bind:cursor
	rowHref={(t) => `/tickets/${t.id}`}
	rowClass={(t) => cx(t.merged_into && 'opacity-60', current === t.id && 'bg-accent-soft/40')}
	{toolbar}
	{filters}
	{activeFilters}
	{bulk}
	{matching}
	{empty}
	{chrome}
	{onrowclick}
	{onrowkey}
	{sections}
	{columns}
>
	{#snippet footer()}
		{#if pagination && list.data && (list.data.next || list.data.prev || list.data.total > list.rows.length)}
			<Pagination
				shown={list.rows.length}
				total={list.data.total}
				exact={list.data.total_exact}
				hasPrev={!!list.data.prev}
				hasNext={!!list.data.next}
				pageSize={list.pageSize}
				onprev={list.prev}
				onnext={list.next}
				onfirst={list.first}
				onpagesize={list.setPageSize}
			/>
		{/if}
	{/snippet}
</DataTable>
