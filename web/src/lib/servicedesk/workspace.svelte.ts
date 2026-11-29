/** The ticket page's workspace (T4): presence, previous / next through the list, labels for links and fields. */
import { api } from '#lib/api.js';
import { onLive } from '#lib/live.svelte.js';
import { session } from '#lib/session.svelte.js';
import type { Page, Ticket } from '#lib/types.js';
import type { AlertSeverity, PresenceViewer, TicketFieldDef, TicketLinkKind } from './types.js';

// --- presence ------------------------------------------------------------------------------------

/** How often the page tells the server it's still open (entries lapse after 30 s). */
const BEAT_MS = 15_000;

/**
 * Keeps the server told that this user has the ticket open (and whether they're replying), and
 * keeps `viewers` current from the server's answers and `ticket_presence` events. Call during
 * component init.
 */
export function presence(ticketId: () => string, replying: () => boolean) {
	const s = $state<{ viewers: PresenceViewer[] }>({ viewers: [] });
	let current = '';
	async function beat(id: string, state: 'viewing' | 'replying') {
		try {
			const r = await api.post<{ viewers: PresenceViewer[] }>(`/tickets/${id}/presence`, { state });
			if (id === current) s.viewers = r.viewers;
		} catch {
			/* presence is best effort */
		}
	}
	$effect(() => {
		const id = ticketId();
		const state = replying() ? 'replying' : 'viewing';
		current = id;
		beat(id, state);
		const i = setInterval(() => beat(id, state), BEAT_MS);
		return () => clearInterval(i);
	});
	// Leaving the ticket (another ticket, another page, closing the tab).
	$effect(() => {
		const id = ticketId();
		const leave = () => fetch(`/api/tickets/${id}/presence`, { method: 'DELETE', credentials: 'same-origin', keepalive: true }).catch(() => {});
		window.addEventListener('pagehide', leave);
		return () => {
			window.removeEventListener('pagehide', leave);
			leave();
		};
	});
	onLive((e) => {
		if (e.type === 'ticket_presence' && e.id === current) s.viewers = e.viewers;
	});
	return {
		/** Everyone else on the ticket, longest first. */
		get others() {
			return s.viewers.filter((v) => v.user_id !== session.user?.id);
		},
		get replying() {
			return s.viewers.filter((v) => v.user_id !== session.user?.id && v.state === 'replying');
		}
	};
}

/** "Alex", "Alex and Bo", "Alex, Bo and Cy". */
export function names(list: { name: string }[]): string {
	const n = list.map((x) => x.name);
	return n.length <= 1 ? (n[0] ?? '') : `${n.slice(0, -1).join(', ')} and ${n[n.length - 1]}`;
}

// --- previous / next through the list ------------------------------------------------------------

/**
 * The ticket list writes its query string (e.g. `view=open&sort=updated&dir=desc`) here when a
 * row is opened; the ticket page walks that list. Absent: no arrows.
 */
export const LIST_QUERY_KEY = 'tickets:list-query';

export function listQuery(): string | null {
	try {
		return sessionStorage.getItem(LIST_QUERY_KEY);
	} catch {
		return null;
	}
}

/** The tickets before and after `id` in the stored list (its first 200 rows), or null without one. */
export async function neighbours(id: string): Promise<{ prev: Ticket | null; next: Ticket | null; position: number; total: number } | null> {
	const q = listQuery();
	if (q === null) return null;
	const params = new URLSearchParams(q);
	for (const k of ['after', 'before', 'limit']) params.delete(k);
	params.set('limit', '200');
	const p = await api.get<Page<Ticket>>(`/tickets?${params}`);
	const i = p.items.findIndex((t) => t.id === id);
	if (i < 0) return null;
	return { prev: p.items[i - 1] ?? null, next: p.items[i + 1] ?? null, position: i + 1, total: p.items.length };
}

// --- labels ---------------------------------------------------------------------------------------

export const linkKinds: { value: TicketLinkKind; label: string }[] = [
	{ value: 'related', label: 'Related to' },
	{ value: 'duplicate', label: 'Duplicate of' },
	{ value: 'caused_by', label: 'Caused by' },
	{ value: 'blocks', label: 'Blocks' }
];

export const severityTone: Record<AlertSeverity, 'info' | 'warning' | 'danger'> = { info: 'info', warning: 'warning', danger: 'danger' };

/** The ticket fields that apply on a board and type (empty scopes mean all). */
export function fieldsFor(all: TicketFieldDef[], boardId: string, typeId: string | null): TicketFieldDef[] {
	return all.filter((f) => (!f.board_ids.length || f.board_ids.includes(boardId)) && (!f.type_ids.length || (!!typeId && f.type_ids.includes(typeId))));
}

/** A custom field's value as text. */
export function fieldText(kind: string, v: unknown): string {
	if (v === null || v === undefined || v === '') return '–';
	if (kind === 'bool') return v ? 'Yes' : 'No';
	if (kind === 'date') return new Date(`${v}T00:00:00`).toLocaleDateString();
	return String(v);
}

/** Initials for an avatar: "Dana Admin" → "DA". */
export function initials(name: string): string {
	const parts = name.trim().split(/\s+/).filter(Boolean);
	return ((parts[0]?.[0] ?? '?') + (parts.length > 1 ? parts[parts.length - 1][0] : '')).toUpperCase();
}
