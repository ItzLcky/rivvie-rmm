/**
 * Mocks for the ticketing core (docs/design/ticketing-revamp.md, T0): categories, the new
 * ticket fields and the detail's people, children and contracts. mock.ts spreads these into its
 * tickets and routes; later tracks add sibling files.
 */
import { NOW } from '../mock.js';


const ahead = (mins: number) => new Date(NOW.getTime() + mins * 60_000).toISOString();

export const ticketCategories = [
	{ id: 'cat-hw', parent_id: null, name: 'Hardware', depth: 1, position: 0, board_ids: [], default_priority: null, default_team_id: null, archived: false },
	{ id: 'cat-printer', parent_id: 'cat-hw', name: 'Printer', depth: 2, position: 0, board_ids: [], default_priority: null, default_team_id: null, archived: false },
	{ id: 'cat-toner', parent_id: 'cat-printer', name: 'Toner and drums', depth: 3, position: 0, board_ids: [], default_priority: 3, default_team_id: null, archived: false },
	{ id: 'cat-jam', parent_id: 'cat-printer', name: 'Paper jams', depth: 3, position: 1, board_ids: [], default_priority: null, default_team_id: null, archived: false },
	{ id: 'cat-laptop', parent_id: 'cat-hw', name: 'Laptops', depth: 2, position: 1, board_ids: [], default_priority: null, default_team_id: null, archived: false },
	{ id: 'cat-sw', parent_id: null, name: 'Software', depth: 1, position: 1, board_ids: ['b-desk'], default_priority: null, default_team_id: null, archived: false },
	{ id: 'cat-m365', parent_id: 'cat-sw', name: 'Microsoft 365', depth: 2, position: 0, board_ids: [], default_priority: 2, default_team_id: null, archived: false },
	{ id: 'cat-net', parent_id: null, name: 'Network', depth: 1, position: 2, board_ids: [], default_priority: null, default_team_id: null, archived: false },
	{ id: 'cat-old', parent_id: null, name: 'Fax', depth: 1, position: 3, board_ids: [], default_priority: null, default_team_id: null, archived: true }
];

/** The new columns every ticket row carries, with a few tickets filled in. */
export function coreTicket(id: string): Record<string, unknown> {
	const base = {
		category_id: null, category_name: null, parent_id: null, parent_number: null, parent_subject: null, child_count: 0, open_children: 0,
		due_at: null, follow_up_at: null, snoozed: false, estimated_minutes: null, minutes_logged: 0, contract_id: null, contract_name: null,
		billing: 'default', resolution: '', cc: [], reopens: 0, board_rank: null, contact_vip: false, resources: []
	};
	if (id === 't-1')
		return {
			...base, category_id: 'cat-toner', category_name: 'Hardware › Printer › Toner and drums', child_count: 1, open_children: 0, due_at: ahead(60 * 26),
			estimated_minutes: 120, minutes_logged: 45, contract_id: 'k-acme', contract_name: 'Acme managed services', cc: ['it@acme.example'],
			resources: [{ id: 'u-2', name: 'Terry Tech' }]
		};
	if (id === 't-6') return { ...base, parent_id: 't-1', parent_number: 10401, parent_subject: 'Printer on the second floor prints blank pages', resolution: 'Reset the cached password.', reopens: 1 };
	if (id === 't-3') return { ...base, follow_up_at: ahead(60 * 18), snoozed: true };
	return base;
}

/** What the detail adds: followers, children, the client's contracts. */
export function coreDetail(id: string, clientId: string | null): Record<string, unknown> {
	return {
		followers: id === 't-1' ? [{ id: 'u-2', name: 'Terry Tech' }] : [],
		following: false,
		children: id === 't-1' ? [{ id: 't-6', number: 10406, subject: 'Outlook keeps asking for a password', status_name: 'Resolved', status_category: 'resolved', assignee_name: null }] : [],
		contracts: clientId === 'c-acme' ? [{ id: 'k-acme', name: 'Acme managed services' }] : []
	};
}

/** Extra fields for `/tickets/meta`. */
export const coreMeta = () => ({ categories: ticketCategories, tags: [{ id: 'tag-vip', name: 'VIP', color: 'amber' }] });

/** GET routes this file answers; undefined for the rest. */
export function coreRoute(path: string): unknown {
	if (path === '/ticket-categories') return ticketCategories;
	return undefined;
}

