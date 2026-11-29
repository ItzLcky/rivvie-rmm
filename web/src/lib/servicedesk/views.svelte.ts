/**
 * The ticket list as a workspace (docs/design/ticketing-revamp.md, T2): the built-in views, the
 * filter fields, and how the page's URL turns into a list request.
 *
 * Extension points: a built-in view is an entry in `builtinViews` (and an arm of the server's
 * `view_clause`); a filter is an entry in `filterFields` (and a field of the server's
 * `ListQuery`, plus its key in `api/views.rs`).
 */
import { api, ApiError } from '#lib/api.js';
import { page } from '$app/state';
import { clientId } from '#lib/scope.svelte.js';
import { toast } from '#lib/toast.svelte.js';
import type { Ticket } from '#lib/types.js';
import { categories, priorities, sourceLabels } from './tickets.svelte.js';
import type { TicketViewCounts } from './types.js';

export interface BuiltinView {
	value: string;
	label: string;
	/** The `/tickets/summary` count shown next to it. */
	count?: keyof TicketViewCounts;
	/** Shown only to technicians, members of a team, or users who see every client (triage). */
	only?: 'technician' | 'team' | 'all_clients';
}

/** The rail's built-in views, in order; `g` then 1-9 (0 for the tenth) opens one. */
export const builtinViews: BuiltinView[] = [
	{ value: 'mine', label: 'My open', count: 'mine', only: 'technician' },
	{ value: 'team', label: 'My teams', count: 'team', only: 'team' },
	{ value: 'unassigned', label: 'Unassigned', count: 'unassigned' },
	{ value: 'open', label: 'Open', count: 'open' },
	{ value: 'waiting', label: 'Waiting', count: 'waiting' },
	{ value: 'due_soon', label: 'Due soon', count: 'due_soon' },
	{ value: 'breached', label: 'SLA missed', count: 'breached' },
	{ value: 'following', label: 'Following', count: 'following', only: 'technician' },
	{ value: 'snoozed', label: 'Snoozed', count: 'snoozed' },
	{ value: 'approvals', label: 'Approvals', only: 'technician' },
	{ value: 'triage', label: 'Triage', count: 'triage', only: 'all_clients' },
	{ value: 'recent', label: 'Recently resolved', count: 'recent' },
	{ value: 'done', label: 'Resolved & closed' },
	{ value: 'all', label: 'All' }
];

export const groupings = [
	{ value: '', label: 'No grouping' },
	{ value: 'status', label: 'Status' },
	{ value: 'owner', label: 'Owner' },
	{ value: 'priority', label: 'Priority' },
	{ value: 'client', label: 'Client' },
	{ value: 'board', label: 'Board' },
	{ value: 'category', label: 'Category' },
	{ value: 'team', label: 'Team' },
	{ value: 'type', label: 'Type' }
];

export type FilterKind = 'multi' | 'range' | 'flag';
export interface FilterOption { value: string; label: string }
export interface FilterField {
	/** The URL key; the list request uses `api` (or the same name). */
	key: string;
	api?: string;
	label: string;
	kind: FilterKind;
	/** For ranges: the `_to` key is `<key>_to` and the `_from` key `<key>_from`. */
	presets?: FilterOption[];
}

/** Every filter the bar offers. Options for the multi-valued ones come from `/tickets/meta`. */
export const filterFields: FilterField[] = [
	{ key: 'board', api: 'board_id', label: 'Board', kind: 'multi' },
	{ key: 'status_category', label: 'Status kind', kind: 'multi' },
	{ key: 'status_name', label: 'Status', kind: 'multi' },
	{ key: 'priority', label: 'Priority', kind: 'multi' },
	{ key: 'assignee', label: 'Owner', kind: 'multi' },
	{ key: 'resource', label: 'Resource', kind: 'multi' },
	{ key: 'team', label: 'Team', kind: 'multi' },
	{ key: 'client_id', label: 'Client', kind: 'multi' },
	{ key: 'type_id', label: 'Type', kind: 'multi' },
	{ key: 'category_id', label: 'Category', kind: 'multi' },
	{ key: 'source', label: 'Source', kind: 'multi' },
	{ key: 'tag', label: 'Tags', kind: 'multi' },
	{ key: 'sla', label: 'SLA', kind: 'multi' },
	{ key: 'has_parent', label: 'Is a child', kind: 'flag' },
	{ key: 'is_parent', label: 'Has children', kind: 'flag' },
	{ key: 'unread', label: 'Unread', kind: 'flag' },
	{ key: 'vip', label: 'VIP contact', kind: 'flag' },
	{ key: 'created', label: 'Created', kind: 'range', presets: past() },
	{ key: 'updated', label: 'Updated', kind: 'range', presets: past() },
	{ key: 'resolved', label: 'Resolved', kind: 'range', presets: past() },
	{
		key: 'due',
		label: 'Due',
		kind: 'range',
		presets: [
			{ value: '|now', label: 'Overdue' },
			{ value: 'now|+1d', label: 'In the next day' },
			{ value: 'now|+7d', label: 'In the next week' }
		]
	}
];

/** `from|to` presets for a past range. */
function past(): FilterOption[] {
	return [
		{ value: '-1d|', label: 'Last 24 hours' },
		{ value: '-7d|', label: 'Last 7 days' },
		{ value: '-30d|', label: 'Last 30 days' },
		{ value: '|-7d', label: 'More than 7 days ago' },
		{ value: '|-30d', label: 'More than 30 days ago' }
	];
}

export const slaStates: FilterOption[] = [
	{ value: 'ok', label: 'On track' },
	{ value: 'warning', label: 'At risk' },
	{ value: 'breached', label: 'Missed' },
	{ value: 'paused', label: 'Paused' }
];

/** Every URL key the page reads: what a saved view keeps (same list as the server's). */
export const viewKeys = [
	'client', 'view', 'q', 'board', 'status_id', 'status_category', 'status_name', 'priority', 'assignee', 'resource', 'person', 'team',
	'client_id', 'site_id', 'contact_id', 'type_id', 'category_id', 'source', 'tag', 'sla', 'has_parent', 'is_parent', 'unread', 'vip',
	'snoozed', 'created_from', 'created_to', 'updated_from', 'updated_to', 'resolved_from', 'resolved_to', 'due_from', 'due_to', 'cf',
	'cfv', 'group', 'layout', 'sort', 'dir'
];
/** Keys that are about how the list looks, not which tickets it holds. */
const LOOK = ['client', 'view', 'q', 'group', 'layout', 'sort', 'dir'];

const url = () => page.url.searchParams;

/** The list request's filters from the URL (no sort, cursor or grouping). */
export function listParams(): Record<string, string> {
	const out: Record<string, string> = {};
	const s = url();
	for (const k of viewKeys) {
		if (['group', 'layout', 'sort', 'dir', 'client', 'board'].includes(k)) continue;
		const v = s.get(k);
		if (v) out[k] = v;
	}
	if (s.get('board')) out.board_id = s.get('board')!;
	// A client filter wins over the client the app is scoped to.
	if (!out.client_id && clientId()) out.client_id = clientId();
	if (!s.get('cf')) delete out.cfv;
	return out;
}

/** How many filters (not the view, search or layout) are set. */
export function activeFilterCount(): number {
	const s = url();
	const keys = new Set<string>();
	for (const k of viewKeys) if (!LOOK.includes(k) && s.get(k) && k !== 'cfv') keys.add(k.replace(/_(from|to)$/, ''));
	return keys.size;
}

/** A comma-separated URL value as a list. */
export const values = (v: string | null | undefined) => (v ? v.split(',').filter(Boolean) : []);

/** Labels of the fixed option lists. */
export const fixedOptions: Record<string, FilterOption[]> = {
	status_category: categories.map((c) => ({ value: c.value, label: c.label })),
	priority: priorities.map((p) => ({ value: String(p.value), label: p.label })),
	source: Object.entries(sourceLabels).map(([value, label]) => ({ value, label })),
	sla: slaStates,
	has_parent: [{ value: '1', label: 'Yes' }, { value: '0', label: 'No' }],
	is_parent: [{ value: '1', label: 'Yes' }, { value: '0', label: 'No' }],
	unread: [{ value: '1', label: 'Yes' }, { value: '0', label: 'No' }],
	vip: [{ value: '1', label: 'Yes' }, { value: '0', label: 'No' }]
};

/** Asks for a resolution when a status needs one (the board's drag, the status menus). */
export const resolutionAsk = $state<{ ticket: Ticket | null; resolve: (text: string | null) => void }>({ ticket: null, resolve: () => {} });

function askResolution(t: Ticket): Promise<string | null> {
	return new Promise((resolve) => {
		resolutionAsk.ticket = t;
		resolutionAsk.resolve = (text) => {
			resolutionAsk.ticket = null;
			resolve(text);
		};
	});
}

/**
 * Runs a status change by a person, and when the status needs a resolution asks for one, adds
 * it and tries again. A status that needs logged time says so. Returns whether it went through.
 */
export async function withStatusGate(t: Ticket, run: () => Promise<unknown>): Promise<boolean> {
	for (let attempt = 0; attempt < 2; attempt++) {
		try {
			await run();
			return true;
		} catch (e) {
			const field = e instanceof ApiError ? (e.data?.field as string | undefined) : undefined;
			if (field === 'resolution' && attempt === 0) {
				const text = await askResolution(t);
				if (!text) return false;
				try {
					await api.post(`/tickets/${t.id}/events`, { kind: 'resolution', body: text });
				} catch (err) {
					toast.error(err);
					return false;
				}
				continue;
			}
			toast.error(field === 'time' ? new Error(`${(e as Error).message} Log time on the ticket first.`) : e);
			return false;
		}
	}
	return false;
}

/** Downloads the CSV of the selected tickets, or of every ticket matching `query`. */
export async function exportCsv(sel: { ids?: string[]; query?: string }) {
	const res = sel.ids
		? await fetch('/api/tickets/export', { method: 'POST', credentials: 'same-origin', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ ids: sel.ids }) })
		: await fetch(`/api/tickets/export${sel.query ?? ''}`, { credentials: 'same-origin' });
	if (!res.ok) {
		const data = res.headers.get('content-type')?.includes('json') ? await res.json() : null;
		throw new ApiError(res.status, data?.error ?? res.statusText, data);
	}
	const name = /filename="([^"]+)"/.exec(res.headers.get('content-disposition') ?? '')?.[1] ?? 'tickets.csv';
	const href = URL.createObjectURL(await res.blob());
	const a = document.createElement('a');
	a.href = href;
	a.download = name;
	a.click();
	setTimeout(() => URL.revokeObjectURL(href), 1000);
}

