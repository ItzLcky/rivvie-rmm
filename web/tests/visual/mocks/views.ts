/**
 * Mocks for the ticket list as a workspace (docs/design/ticketing-revamp.md, T2): the list's
 * markers and tags, the views' counts, saved ticket views, groups and the kanban board. mock.ts
 * spreads `viewsTicket` into its tickets and asks `viewsRoute` first.
 */
import { NOW } from '../mock.js';

const ago = (mins: number) => new Date(NOW.getTime() - mins * 60_000).toISOString();
type Row = Record<string, unknown> & { id: string; status_id?: unknown; status_category?: unknown };
type Board = { id: string; name: string; statuses: { id: string; name: string; category: string; position: number }[] };

/** The list's extra fields: tags, unread and who wrote last, attachments. */
export function viewsTicket(id: string): Record<string, unknown> {
	const base = { tags: [], has_attachments: false, custom_fields: {}, unread: false, last_reply_by: null, last_reply_at: null };
	if (id === 't-1') return { ...base, has_attachments: true, last_reply_by: 'client', last_reply_at: ago(45), tags: [{ id: 'tag-vip', name: 'VIP', color: 'amber' }] };
	if (id === 't-4') return { ...base, unread: true, last_reply_by: 'client', last_reply_at: ago(80) };
	if (id === 't-3') return { ...base, last_reply_by: 'us', last_reply_at: ago(60 * 3) };
	return base;
}

const ticketViews = () => [
	{ id: 'tv-1', page: 'tickets', name: 'P1 and P2', shared: false, query: 'priority=1%2C2', hidden_columns: null, column_order: null, position: 0, is_default: false, client_id: null, owner_id: 'u-1', owner_name: 'Dana Admin', can_edit: true, created_at: ago(60 * 24 * 3), updated_at: ago(60 * 24 * 3) },
	{ id: 'tv-2', page: 'tickets', name: 'Desk board', shared: true, query: 'board=b-desk&layout=board', hidden_columns: null, column_order: null, position: 0, is_default: false, client_id: null, owner_id: 'u-2', owner_name: 'Terry Tech', can_edit: false, created_at: ago(60 * 24 * 9), updated_at: ago(60 * 24 * 9) }
];

const groupLabel: Record<string, (t: Row) => [string, string]> = {
	status: (t) => [String(t.status_name).toLowerCase(), String(t.status_name)],
	priority: (t) => [String(t.priority), `P${t.priority}`],
	owner: (t) => [String(t.assignee_id ?? 'none'), String(t.assignee_name ?? 'Unassigned')],
	client: (t) => [String(t.client_id ?? 'none'), String(t.client_name ?? 'Triage')]
};

/** GET routes this file answers; undefined for the rest. */
export function viewsRoute(path: string, q: URLSearchParams, data: { list: (q: URLSearchParams) => Row[]; boards: Board[] }): unknown {
	if (path === '/tickets/summary')
		return { open: 4, mine: 1, unassigned: 2, triage: 1, waiting: 1, team: 0, breached: 0, snoozed: 1, following: 1, due_soon: 1, recent: 1, boards: { 'b-desk': 3, 'b-alerts': 1 } };
	if (path === '/saved-views' && q.get('page') === 'tickets') return ticketViews();
	if (path === '/saved-views/default') return {};
	if (path === '/tickets/groups') {
		const by = groupLabel[q.get('group') ?? ''] ?? groupLabel.status;
		const out = new Map<string, { value: string; label: string; count: number }>();
		for (const t of data.list(q)) {
			const [value, label] = by(t);
			out.set(value, { value, label, count: (out.get(value)?.count ?? 0) + 1 });
		}
		return [...out.values()];
	}
	if (path === '/tickets' && q.get('group') && q.get('group_value')) {
		const by = groupLabel[q.get('group')!] ?? groupLabel.status;
		const items = data.list(q).filter((t) => by(t)[0] === q.get('group_value'));
		return { items, next: null, prev: null, total: items.length, total_exact: true };
	}
	if (path === '/tickets/kanban') {
		const board = data.boards.find((b) => b.id === q.get('board_id')) ?? data.boards[0];
		const all = data.list(new URLSearchParams({ view: 'all' })).filter((t) => t.board_id === board.id);
		return {
			board: { id: board.id, name: board.name },
			columns: board.statuses.map((s) => {
				const items = all.filter((t) => t.status_id === s.id);
				return { status: { ...s, color: '', require_resolution: s.category === 'resolved', require_time: false }, items, next: null, prev: null, total: items.length, total_exact: true };
			})
		};
	}
	return undefined;
}
