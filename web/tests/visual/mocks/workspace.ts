/**
 * Mocks for the ticket workspace (docs/design/ticketing-revamp.md, T4): ticket custom fields,
 * links, alert notes, the contact and client cards, context and devices, presence. mock.ts
 * spreads these into the ticket detail (its tags come from the ticket row, as on the server), `/tickets/meta` and `/custom-fields`, and asks
 * `workspaceRoute` first for the routes below.
 */
import { NOW } from '../mock.js';

const ago = (mins: number) => new Date(NOW.getTime() - mins * 60_000).toISOString();

const scope = { board_ids: [] as string[], type_ids: [] as string[], required_on: 'never', portal_visible: false, portal_editable: false };

/** Ticket custom field definitions (also listed on the Fields settings page). */
export const ticketFieldDefs = [
	{ id: 'cf-po', entity: 'ticket', name: 'po_number', label: 'PO number', description: '', kind: 'text', options: [], client_id: null, client_name: null, script_writable: false, position: 0, in_use: 4, ...scope, board_ids: ['b-desk'], required_on: 'create', portal_visible: true },
	{ id: 'cf-room', entity: 'ticket', name: 'room', label: 'Room', description: 'Where the device is', kind: 'select', options: ['Reception', 'Kitchen', 'Board room'], client_id: null, client_name: null, script_writable: false, position: 1, in_use: 2, ...scope, type_ids: ['tt-0'], required_on: 'resolve' },
	{ id: 'cf-onsite', entity: 'ticket', name: 'onsite', label: 'Needs a visit', description: '', kind: 'bool', options: [], client_id: null, client_name: null, script_writable: false, position: 2, in_use: 1, ...scope }
];

/** Extra fields for `/tickets/meta`. */
export const workspaceMeta = () => ({ custom_fields: ticketFieldDefs });

const value = (f: (typeof ticketFieldDefs)[number], v: unknown) => ({
	field_id: f.id, name: f.name, label: f.label, description: f.description, kind: f.kind, options: f.options, required_on: f.required_on,
	portal_visible: f.portal_visible, portal_editable: f.portal_editable, applies: true, value: v, updated_at: v === null ? null : ago(280), updated_by_name: v === null ? null : 'Dana Admin'
});

/** What the ticket page adds to the detail. */
export function workspaceDetail(id: string, clientId: string | null): Record<string, unknown> {
	const acme = clientId === 'c-acme';
	const base = {
		summary: '', custom_fields: [] as unknown[], links: [] as unknown[], merged: [] as unknown[], alerts: [] as unknown[], alert_notes: [] as unknown[], approval_state: 'none',
		contact: null as unknown, client: clientId ? { id: clientId, name: acme ? 'Acme Corp' : 'Client', billing_address: acme ? '12 Harbour Road\nPortsmouth PO1 2AB' : '', sla_policy_name: 'Standard' } : null
	};
	if (id === 't-1')
		return {
			...base,
			summary: 'Drum is worn: replacement ordered, arrives tomorrow. Ann uses the reception printer until then.',
			custom_fields: [value(ticketFieldDefs[0], 'PO-20931'), value(ticketFieldDefs[1], 'Kitchen'), value(ticketFieldDefs[2], null)],
			links: [{ id: 't-5', number: 10405, subject: 'Renew the SSL certificate for the intranet', status_name: 'In progress', status_category: 'open', kind: 'related', outgoing: true, label: 'Related to' }],
			merged: [{ id: 't-9', number: 10409, subject: 'Printer broken again', merged_at: ago(240) }],
			alert_notes: [{ id: 'an-1', body: 'No on-site work without a PO number from Ann.', severity: 'danger' }],
			approval_state: 'pending',
			contact: { id: 'ct-ann', name: 'Ann Lopez', email: 'ann@acme.example', phone: '+1 555 0101', job_title: 'Office manager', vip: true, is_primary: true, portal_enabled: true, portal_last_login_at: ago(60 * 26) }
		};
	if (id === 't-6')
		return { ...base, contact: { id: 'ct-raj', name: 'Raj Patel', email: 'raj@acme.example', phone: '', job_title: 'Warehouse lead', vip: false, is_primary: false, portal_enabled: false, portal_last_login_at: null } };
	if (id === 't-2') return { ...base, alerts: [{ id: 'al-1', title: 'Disk at or above 95%', severity: 'critical', resolved: false, hostname: 'acme-fs01', opened_at: ago(60) }] };
	return base;
}

const brief = (id: string, number: number, subject: string, status_name: string, status_category: string, mins: number) => ({
	id, number, subject, status_name, status_category, priority: 3, assignee_name: 'Dana Admin', created_at: ago(mins + 60), updated_at: ago(mins), resolved_at: status_category === 'resolved' ? ago(mins) : null
});

/** GET routes this file answers; undefined for the rest. */
export function workspaceRoute(path: string): unknown {
	let m: RegExpMatchArray | null;
	if ((m = path.match(/^\/tickets\/([^/]+)\/context$/)))
		return m[1] === 't-1'
			? {
					contact_open: [brief('t-8', 10408, 'Add Ann to the finance shared mailbox', 'New', 'new', 90)],
					contact_closed: [brief('t-7', 10407, 'Laptop battery swells', 'Resolved', 'resolved', 60 * 24 * 9)],
					devices: [
						{ id: 'a-1', hostname: 'acme-dc01', site_name: 'Head office', os_name: 'Windows Server 2022', last_seen: ago(1), online: true, by_mdm: false, by_login: 'ACME\\alopez', on_tickets: 2, linked: false },
						{ id: 'a-3', hostname: 'acme-web01', site_name: 'Head office', os_name: 'Ubuntu 24.04', last_seen: ago(1), online: true, by_mdm: false, by_login: null, on_tickets: 1, linked: true }
					],
					device_tickets: [brief('t-5', 10405, 'Renew the SSL certificate for the intranet', 'In progress', 'open', 300)]
				}
			: { contact_open: [], contact_closed: [], devices: [], device_tickets: [] };
	if ((m = path.match(/^\/clients\/([^/]+)\/alert-notes$/)))
		return m[1] === 'c-acme'
			? [
					{ id: 'an-1', client_id: 'c-acme', body: 'No on-site work without a PO number from Ann.', severity: 'danger', show_on_tickets: true, created_by_name: 'Dana Admin', created_at: ago(60 * 24 * 30), updated_at: ago(60 * 24 * 30) },
					{ id: 'an-2', client_id: 'c-acme', body: 'Parking is at the back; sign in at reception.', severity: 'info', show_on_tickets: false, created_by_name: 'Terry Tech', created_at: ago(60 * 24 * 12), updated_at: ago(60 * 24 * 12) }
				]
			: [];
	if (path === '/tickets/duplicates') return [];
	if (path === '/tickets/devices') return [];
	return undefined;
}

/** POST routes this file answers (presence); undefined for the rest. */
export function workspacePost(path: string): unknown {
	const m = path.match(/^\/tickets\/([^/]+)\/presence$/);
	if (m)
		return {
			viewers: [
				{ user_id: 'u-1', name: 'Dana Admin', state: 'viewing', since: ago(3) },
				...(m[1] === 't-1' ? [{ user_id: 'u-2', name: 'Terry Tech', state: 'replying', since: ago(1) }] : [])
			]
		};
	return undefined;
}
