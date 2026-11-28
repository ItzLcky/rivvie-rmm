/**
 * Mocks for portal, knowledge and reporting (docs/design/ticketing-revamp.md, T5): the portal's
 * request catalog, ticket page and approvals, article suggestions, the service desk dashboard,
 * ticket analysis and the request catalog settings. mock.ts asks `portalRoute` first for GETs.
 */
// mock.ts's frozen clock, repeated: this module's data is built when it loads, before mock.ts has run.
const NOW = new Date('2026-06-15T14:30:00Z');

const ago = (mins: number) => new Date(NOW.getTime() - mins * 60_000).toISOString();
const day = (back: number) => new Date(NOW.getTime() - back * 86_400_000).toISOString().slice(0, 10);

const questions = [
	{ id: 'rq-1', position: 0, label: 'Who is it for?', help: 'Their name and start date.', kind: 'text', options: [], required: true, field_id: null, field_label: null },
	{ id: 'rq-2', position: 1, label: 'Model', help: '', kind: 'select', options: ['13-inch, light', '15-inch, powerful'], required: true, field_id: null, field_label: null },
	{ id: 'rq-3', position: 2, label: 'PO number', help: 'From your purchasing team.', kind: 'text', options: [], required: false, field_id: 'cf-po', field_label: 'PO number' },
	{ id: 'rq-4', position: 3, label: 'Their manager has agreed', help: '', kind: 'checkbox', options: [], required: true, field_id: null, field_label: null },
	{ id: 'rq-5', position: 4, label: 'Signed order form', help: '', kind: 'file', options: [], required: false, field_id: null, field_label: null }
];

export const requestForms = [
	{ id: 'rf-laptop', name: 'New laptop', description: 'Order a laptop for a new starter or to replace an old one.', icon: 'laptop', type_id: 'tt-1', type_name: 'Service request', category_id: null, category_name: null, board_id: 'b-desk', board_name: 'Service Desk', template_id: 'tt-starter', template_name: 'New starter', client_ids: [], position: 0, enabled: true, questions, used: 12, updated_at: ago(60 * 24 * 3) },
	{ id: 'rf-password', name: 'Password reset', description: 'Locked out, or a password expired.', icon: 'key-round', type_id: 'tt-1', type_name: 'Service request', category_id: null, category_name: null, board_id: null, board_name: null, template_id: null, template_name: null, client_ids: [], position: 1, enabled: true, questions: [questions[0]], used: 40, updated_at: ago(60 * 24 * 9) },
	{ id: 'rf-leaver', name: 'Someone is leaving', description: 'Turn off their accounts and collect their equipment.', icon: 'user-minus', type_id: null, type_name: null, category_id: null, category_name: null, board_id: null, board_name: null, template_id: 'tt-leaver', template_name: 'Leaver', client_ids: ['c-acme'], position: 2, enabled: true, questions: [questions[0]], used: 3, updated_at: ago(60 * 24 * 20) },
	{ id: 'rf-printer', name: 'Printer problem', description: '', icon: 'printer', type_id: 'tt-0', type_name: 'Incident', category_id: null, category_name: null, board_id: null, board_name: null, template_id: null, template_name: null, client_ids: [], position: 3, enabled: false, questions: [], used: 0, updated_at: ago(60 * 24 * 40) }
];

const portalCatalog = requestForms
	.filter((f) => f.enabled)
	.map((f) => ({ id: f.id, name: f.name, description: f.description, icon: f.icon, questions: f.questions.map(({ id, label, help, kind, required, options }) => ({ id, label, help, kind, required, options })) }));

const portalTicket = {
	id: 'pt-1', number: 1042, subject: 'Printer on the second floor jams', status_name: 'In progress', status_category: 'open', portal_label: "We're on it", priority: 3,
	contact_name: 'Ann Lopez', created_at: ago(60 * 26), last_activity_at: ago(45), merged_into: null, resolved_at: null, merged_into_number: null,
	events: [
		{ id: 1, kind: 'created', author_kind: 'contact', author_name: 'Ann Lopez', body: 'The printer by the kitchen jams on every second page.\n\n**Model**  \nHP LaserJet M404', format: 'md', created_at: ago(60 * 26) },
		{ id: 2, kind: 'reply', author_kind: 'staff', author_name: 'Dana Admin', body: 'Thanks Ann. Two things to try:\n\n1. Fan the paper before loading it.\n2. Check the **rear tray** is closed.\n\nIf it still jams, we will send someone round.', format: 'md', created_at: ago(60 * 3) },
		{ id: 3, kind: 'message', author_kind: 'contact', author_name: 'Ann Lopez', body: 'Still jamming, sorry!', format: null, created_at: ago(45) }
	],
	attachments: [],
	cc: ['facilities@acme.example'],
	can_edit_cc: true,
	fields: [
		{ name: 'po_number', label: 'PO number', description: '', kind: 'text', options: [], value: 'PO-2291', editable: true },
		{ name: 'room', label: 'Room', description: '', kind: 'select', options: ['Reception', 'Kitchen'], value: 'Kitchen', editable: false }
	],
	approval_state: 'pending',
	approvals: [{ id: 'ap-1', step: 1, state: 'pending', comment: '', waiting: true, asked_at: ago(50), decided_at: null }],
	csat: null,
	can_rate: false,
	reopen_until: null,
	can_reopen: false
};

const portalResolved = {
	...portalTicket, id: 'pt-2', number: 1031, subject: 'New starter laptop for Raj', status_name: 'Resolved', status_category: 'resolved', portal_label: '',
	resolved_at: ago(60 * 24 * 2), approval_state: 'approved', approvals: [], cc: [], fields: [], can_rate: true, csat: null,
	reopen_until: ago(-60 * 24 * 5), can_reopen: true,
	events: [
		{ id: 11, kind: 'created', author_kind: 'contact', author_name: 'Ann Lopez', body: 'Raj starts on Monday.', format: null, created_at: ago(60 * 24 * 6) },
		{ id: 12, kind: 'reply', author_kind: 'staff', author_name: 'Dana Admin', body: 'The laptop is on his desk, signed in and ready.', format: 'md', created_at: ago(60 * 24 * 2) }
	]
};

const portalApprovals = [
	{ id: 'ap-1', step: 1, asked_at: ago(50), ticket_id: 'pt-1', number: 1042, subject: 'Printer on the second floor jams', description: 'Replace the printer: about **$420**, delivered tomorrow.', format: 'md', requested_by: 'Dana Admin', can_open: true },
	{ id: 'ap-2', step: 2, asked_at: ago(60 * 20), ticket_id: 'pt-9', number: 1050, subject: 'Adobe licence for the design team', description: 'Three seats for a year.', format: null, requested_by: 'Sam Tech', can_open: false }
];

const suggestions = [
	{ id: 'kb-1', title: 'Fixing paper jams', category: 'Printers', excerpt: 'Most jams come from damp or curled paper…', updated_at: ago(60 * 24 * 30) },
	{ id: 'kb-2', title: 'Ordering equipment', category: 'Purchasing', excerpt: 'What we stock and how long it takes…', updated_at: ago(60 * 24 * 60) }
];

const ticketSuggestions = [
	{ id: 'kb-1', title: 'Fixing paper jams', category: 'Printers', public: true, excerpt: '', uses: 14, used_here: true },
	{ id: 'kb-3', title: 'Kitchen printer: driver and tray quirks', category: 'Runbooks', public: false, excerpt: '', uses: 3, used_here: false }
];

const daily = [3, 5, 2, 6, 4, 1, 0, 7, 5, 4, 6, 3, 5, 4].map((opened, i) => ({ day: day(13 - i), opened, resolved: [2, 4, 3, 5, 5, 1, 0, 4, 6, 3, 5, 4, 2, 3][i] }));

export const deskDashboard = {
	generated_at: NOW.toISOString(), today: day(0),
	open: 23, unassigned: 4, breaching: 2, due_today: 5, waiting_client: 6,
	ageing: { under_1d: 6, '1_3d': 7, '3_7d': 5, '7_30d': 4, over_30d: 1 },
	by_status: [
		{ name: 'New', category: 'new', count: 5 },
		{ name: 'In progress', category: 'open', count: 10 },
		{ name: 'Waiting on client', category: 'waiting_client', count: 6 },
		{ name: 'Waiting on vendor', category: 'waiting_vendor', count: 2 }
	],
	by_board: [
		{ id: 'b-desk', name: 'Service Desk', open: 17, unassigned: 3, breaching: 2 },
		{ id: 'b-alerts', name: 'Alerts', open: 6, unassigned: 1, breaching: 0 }
	],
	technicians: [
		{ id: 'u-1', name: 'Dana Admin', open: 9, due_today: 2, breaching: 1 },
		{ id: 'u-2', name: 'Sam Tech', open: 7, due_today: 3, breaching: 1 },
		{ id: 'u-3', name: 'Lee Support', open: 3, due_today: 0, breaching: 0 }
	],
	waiting: [
		{ id: 't-1', number: 10401, subject: 'Outlook keeps asking for the password', client_name: 'Acme Corp', since: ago(60 * 24 * 4) },
		{ id: 't-3', number: 10398, subject: 'Quote for a new switch', client_name: 'Globex', since: ago(60 * 24 * 2) }
	],
	daily,
	sla: { respond: { met: 88, total: 92, pct: 95.7 }, resolve: { met: 61, total: 70, pct: 87.1 } },
	csat: { good: 31, bad: 2, pct: 93.9 }
};

const breakdown = (name: string, opened: number, resolved: number, reopened: number, median: number) => ({ name, opened, resolved, reopened, median_resolution_mins: median });
export const ticketAnalysis = {
	from: day(29), to: day(0), opened: 112, resolved: 104,
	reopen: { reopened: 6, resolved: 104, pct: 5.8 },
	fcr: { count: 41, eligible: 88, pct: 46.6 },
	first_response_mins: { p50: 22, p75: 48, p90: 130 },
	resolution_mins: { p50: 410, p75: 1300, p90: 3900 },
	by_category: [breakdown('Hardware › Printer', 24, 22, 2, 300), breakdown('Accounts › Password', 31, 31, 0, 25), breakdown('Network › VPN', 12, 10, 1, 900), breakdown('No category', 45, 41, 3, 520)],
	by_type: [breakdown('Incident', 70, 66, 5, 380), breakdown('Service request', 38, 35, 1, 600), breakdown('Alert', 4, 3, 0, 60)],
	ageing: [
		{ name: 'Service Desk', open: 17, under_1d: 5, '1_3d': 5, '3_7d': 4, '7_30d': 3, over_30d: 0 },
		{ name: 'Alerts', open: 6, under_1d: 1, '1_3d': 2, '3_7d': 1, '7_30d': 1, over_30d: 1 }
	],
	technicians: [
		{ name: 'Dana Admin', opened: 48, resolved: 46, open_now: 9, median_first_response_mins: 18, median_resolution_mins: 360, fcr: 20, fcr_eligible: 40, reopened: 2, sla_met: 40, sla_total: 44, csat_good: 15, csat_bad: 1, minutes_logged: 2280 },
		{ name: 'Sam Tech', opened: 41, resolved: 39, open_now: 7, median_first_response_mins: 31, median_resolution_mins: 480, fcr: 14, fcr_eligible: 33, reopened: 3, sla_met: 30, sla_total: 36, csat_good: 11, csat_bad: 1, minutes_logged: 1980 }
	],
	top_contacts: [
		{ name: 'Ann Lopez', client_name: 'Acme Corp', tickets: 9, open_now: 2 },
		{ name: 'Raj Patel', client_name: 'Acme Corp', tickets: 5, open_now: 0 }
	],
	top_devices: [
		{ hostname: 'acme-fs01', client_name: 'Acme Corp', tickets: 6 },
		{ hostname: 'globex-pos-02', client_name: 'Globex', tickets: 3 }
	]
};

/** GET routes for T5; `undefined` when the path isn't one of them. */
export function portalRoute(path: string): unknown {
	if (path === '/portal/catalog') return portalCatalog;
	if (path === '/portal/kb/suggest') return suggestions;
	if (path === '/portal/approvals') return portalApprovals;
	if (path === '/portal/tickets/pt-1') return portalTicket;
	if (path === '/portal/tickets/pt-2') return portalResolved;
	if (path === '/request-forms') return requestForms;
	if (path === '/tickets/dashboard') return deskDashboard;
	if (path === '/reports/tickets') return ticketAnalysis;
	if (/^\/tickets\/[^/]+\/kb-suggestions$/.test(path)) return ticketSuggestions;
	return undefined;
}
