/**
 * Mocks for workflow and automation (docs/design/ticketing-revamp.md, T3): rules and their runs,
 * assignment pools, transitions, recurring tickets, approvals and the one-click approval page.
 * mock.ts asks `rulesRoute` before its own GET routes.
 */
import { NOW } from '../mock.js';

const ago = (mins: number) => new Date(NOW.getTime() - mins * 60_000).toISOString();
const ahead = (mins: number) => new Date(NOW.getTime() + mins * 60_000).toISOString();

// Built on first use: mock.ts imports this file before it has set NOW.
let built: ReturnType<typeof build> | undefined;
function build() {
	const rule = (id: string, extra: Record<string, unknown>) => ({
		id, description: '', enabled: true, position: 0, trigger_config: {}, conditions: { match: 'all', items: [] }, stop: false, board_ids: [],
		created_by_name: 'Dana Admin', created_at: ago(60 * 24 * 20), updated_at: ago(60 * 24 * 2), runs: 0, failures: 0, last_run_at: null, ...extra
	});

	const ticketRules = [
		rule('r-p1', {
			name: 'P1 unassigned for 15 minutes', trigger: 'time', trigger_config: { kind: 'unassigned', minutes: 15, business: false },
			conditions: { match: 'all', items: [{ field: 'priority', op: 'is', value: 1 }] },
			actions: [{ type: 'send_mail', to: 'team', subject: 'P1 still unassigned: {{ticket.number}}', body: 'Nobody has picked this up.' }, { type: 'page_oncall', policy_id: 'ep-1' }],
			runs: 3, last_run_at: ago(180)
		}),
		rule('r-backup', {
			name: 'Backup failure alerts to the Alerts board', trigger: 'created', board_ids: ['b-desk'],
			conditions: { match: 'all', items: [{ field: 'source', op: 'is', value: 'alert' }, { field: 'subject', op: 'contains', value: 'backup' }] },
			actions: [{ type: 'set_board', board_id: 'b-alerts' }, { type: 'set_category', category_id: 'cat-net' }], runs: 12, failures: 1, last_run_at: ago(45)
		}),
		rule('r-vip', {
			name: 'VIP contact: priority up one', trigger: 'created', position: 1, stop: true,
			conditions: { match: 'all', items: [{ field: 'contact_vip', op: 'is', value: true }] }, actions: [{ type: 'set_priority', step: -1 }]
		}),
		rule('r-spam', {
			name: 'Drop out-of-office replies', trigger: 'email_received', enabled: false,
			conditions: { match: 'any', items: [{ field: 'subject', op: 'starts_with', value: 'Automatic reply' }, { field: 'subject', op: 'regex', value: '(?i)out of (the )?office' }] },
			actions: [{ type: 'drop' }]
		})
	];

	const ruleRuns = [
		{ id: 3, ticket_id: 't-2', ticket_number: 10402, trigger: 'created', at: ago(45), ok: true, did: ['Moved to the Alerts board', 'Set the category to Network'], error: null },
		{ id: 2, ticket_id: 't-4', ticket_number: 10404, trigger: 'created', at: ago(60 * 26), ok: false, did: [], error: "that category isn't used on the ticket's board" },
		{ id: 1, ticket_id: 't-5', ticket_number: 10405, trigger: 'created', at: ago(60 * 50), ok: true, did: ['Moved to the Alerts board'], error: null }
	];

	const assignmentPools = [
		{
			id: 'pool-t1', name: 'Tier 1', team_id: 'tm-1', team_name: 'Tier 1', method: 'round_robin', schedule_id: null, skip_away: true, max_open: 15,
			board_ids: ['b-desk'], last_user_id: 'u-2',
			members: [{ id: 'u-1', name: 'Dana Admin', open: 4, away_until: null }, { id: 'u-2', name: 'Terry Tech', open: 7, away_until: ahead(60 * 17) }]
		},
		{ id: 'pool-night', name: 'Out of hours', team_id: 'tm-1', team_name: 'Tier 1', method: 'on_call', schedule_id: 'os-1', skip_away: false, max_open: null, board_ids: [], last_user_id: null, members: [] }
	];

	const st = (s: string) => `b-desk-st-${s}`;
	const transitions = {
		transitions: [
			['new', 'open'], ['new', 'closed'], ['open', 'waiting_client'], ['open', 'waiting_vendor'], ['open', 'resolved'],
			['waiting_client', 'open'], ['waiting_vendor', 'open'], ['resolved', 'open'], ['resolved', 'closed']
		].map(([f, t]) => ({ board_id: 'b-desk', from_status_id: st(f), to_status_id: st(t) })),
		approval_holds: [st('new')]
	};

	const ticketSchedules = [
		{
			id: 'ts-1', name: 'Monthly patch review', enabled: true, template_id: null, template_name: null, subject: 'Patch review {{date}}', body: 'Check last month’s failed patches.',
			client_id: 'c-acme', client_name: 'Acme Corp', site_id: null, contact_id: null, contact_name: null, board_id: 'b-desk', board_name: 'Service Desk',
			type_id: null, category_id: null, priority: 3, assignee_id: null, assignee_name: null, pool_id: 'pool-t1', pool_name: 'Tier 1', team_id: null,
			cron: '0 9 1 * *', timezone: 'Europe/London', lead_minutes: 1440, next_run_at: '2026-07-01T08:00:00Z', last_run_at: ago(60 * 24 * 14),
			last_ticket_id: 't-5', last_ticket_number: 10405, from_ticket_id: null, created_by_name: 'Dana Admin', updated_at: ago(60 * 24 * 30)
		},
		{
			id: 'ts-2', name: 'Quarterly licence check', enabled: false, template_id: null, template_name: null, subject: 'Licence check', body: '',
			client_id: 'c-globex', client_name: 'Globex', site_id: null, contact_id: null, contact_name: null, board_id: null, board_name: null,
			type_id: null, category_id: null, priority: null, assignee_id: 'u-2', assignee_name: 'Terry Tech', pool_id: null, pool_name: null, team_id: null,
			cron: '0 9 1 1,4,7,10 *', timezone: 'UTC', lead_minutes: 0, next_run_at: '2026-07-01T09:00:00Z', last_run_at: null,
			last_ticket_id: null, last_ticket_number: null, from_ticket_id: null, created_by_name: 'Dana Admin', updated_at: ago(60 * 24 * 3)
		}
	];

	const approvals = {
		state: 'pending', waiting: true,
		approvals: [
			{ id: 'ap-1', step: 1, approver_kind: 'primary_contact', user_id: null, contact_id: 'ct-ann', approver_name: 'Ann Lopez', approver_email: 'ann@acme.example', state: 'approved', comment: 'Fine, go ahead.', requested_by_name: 'Dana Admin', requested_at: ago(300), asked_at: ago(300), decided_at: ago(120), decided_by_name: 'Ann Lopez' },
			{ id: 'ap-2', step: 2, approver_kind: 'user', user_id: 'u-1', contact_id: null, approver_name: 'Dana Admin', approver_email: 'dana@northwind.example', state: 'pending', comment: '', requested_by_name: 'Dana Admin', requested_at: ago(300), asked_at: ago(120), decided_at: null, decided_by_name: '' }
		]
	};
	return { ticketRules, ruleRuns, assignmentPools, transitions, ticketSchedules, approvals };
}

/** Extra fields for `/tickets/meta`: the boards' transitions and approval holds. */
export function rulesMeta(): Record<string, unknown> {
	const { transitions } = (built ??= build());
	const by: Record<string, Record<string, string[]>> = {};
	for (const t of transitions.transitions) ((by[t.board_id] ??= {})[t.from_status_id] ??= []).push(t.to_status_id);
	return { workflow: { transitions: by, approval_holds: transitions.approval_holds } };
}

/** GET routes this file answers; undefined for the rest. */
export function rulesRoute(path: string, q: URLSearchParams): unknown {
	const { ticketRules, ruleRuns, assignmentPools, transitions, ticketSchedules, approvals } = (built ??= build());
	let m: RegExpMatchArray | null;
	if (path === '/ticket-rules') return ticketRules;
	if ((m = path.match(/^\/ticket-rules\/([^/]+)\/runs$/))) return m[1] === 'r-backup' ? ruleRuns : [];
	if (path === '/assignment-pools') return assignmentPools;
	if (path === '/board-transitions') return q.get('board_id') === 'b-desk' || !q.get('board_id') ? transitions : { transitions: [], approval_holds: [] };
	if (path === '/account/away') return { away_until: null };
	if (path === '/ticket-schedules') return ticketSchedules;
	if ((m = path.match(/^\/ticket-schedules\/([^/]+)$/))) return ticketSchedules.find((s) => s.id === m![1]);
	if ((m = path.match(/^\/tickets\/([^/]+)\/approvals$/))) return m[1] === 't-1' ? approvals : { state: 'none', waiting: false, approvals: [] };
	if (path === '/approvals') return [{ id: 'ap-2', ticket_id: 't-1', number: 10401, subject: 'Printer on the second floor prints blank pages', client_name: 'Acme Corp', step: 2, asked_at: ago(120) }];
	if (path === '/approve/tok-ok')
		return { number: 10401, subject: 'New laptop for the finance team', approver_name: 'Ann Lopez', step: 1, state: 'pending', description: 'Two ThinkPad T14s for the new starters in finance, about $2,600.', expired: false, company_name: 'Northwind IT' };
	return undefined;
}
