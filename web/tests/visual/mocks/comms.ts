/**
 * Mocks for conversation and email (docs/design/ticketing-revamp.md, T1): a ticket whose
 * timeline has Markdown, mentions, a pinned note, an email to a vendor and their answer; and
 * the email settings (templates, status emails, options, blocked senders). mock.ts asks this
 * file first, with one line.
 */
import { NOW } from '../mock.js';

const ago = (mins: number) => new Date(NOW.getTime() - mins * 60_000).toISOString();

const templates = () => [
	['ticket_created', 'Request received (auto-reply)', 'client', 'Re: {{ticket.subject}}', "Thanks, we've received your request and opened ticket {{ticket.number}}.", ['']],
	['reply', 'Reply from a technician', 'client', 'Update on {{ticket.subject}}', 'Hello {{contact.first_name}},\n\n{{message}}\n\n{{signature}}', ['message', 'signature']],
	['resolved', 'Ticket resolved', 'client', 'Resolved: {{ticket.subject}}', "We've resolved ticket {{ticket.number}}: {{ticket.subject}}.\n\n{{resolution}}", ['resolution', 'message']],
	['closed', 'Ticket closed', 'client', 'Closed: {{ticket.subject}}', 'Ticket {{ticket.number}} is now closed.', ['resolution']],
	['waiting_reminder', 'Waiting on you (reminder)', 'client', 'Waiting for your reply: {{ticket.subject}}', 'Hello {{contact.first_name}},\n\nWe’re waiting for your reply.', ['']],
	['approval_request', 'Approval requested', 'client', 'Approval needed: {{ticket.subject}}', '[Approve]({{approval.approve_url}}) or [Reject]({{approval.reject_url}})', ['approver.name', 'approval.approve_url', 'approval.reject_url']],
	['survey', 'Satisfaction survey', 'client', 'How did we do? {{ticket.subject}}', 'How did we do?', ['survey.good_url', 'survey.bad_url']],
	['assigned', 'Assigned to a technician', 'staff', '[{{company.name}}] {{ticket.number}} assigned to you: {{ticket.subject}}', '{{actor.name}} assigned this ticket to you.', ['actor.name']],
	['mention', 'Mentioned in a note', 'staff', '[{{company.name}}] {{ticket.number}} you were mentioned: {{ticket.subject}}', '{{actor.name}} mentioned you.\n\n{{message}}', ['actor.name', 'message']],
	['sla_warning', 'SLA warning or breach', 'staff', '[{{company.name}}] {{ticket.number}} {{sla.summary}}: {{ticket.subject}}', '{{sla.details}}', ['sla.summary', 'sla.details']]
].map(([event, label, reader, subject, body, extra]) => ({
	event, label, reader, subject, body_md: body, enabled: event !== 'closed', customized: event === 'reply', default_subject: subject, default_body: body,
	extra: (extra as string[]).filter(Boolean), updated_at: event === 'reply' ? ago(60 * 24 * 3) : null
}));

const emailSettings = () => ({
	options: { email_signature: '{{technician.name}}\nNorthwind IT service desk', email_trim_signatures: true, email_history: true },
	templates: templates(),
	common_vars: ['ticket.number', 'ticket.subject', 'ticket.status', 'ticket.priority', 'ticket.url', 'ticket.portal_url', 'contact.name', 'contact.first_name', 'contact.email', 'client.name', 'technician.name', 'technician.first_name', 'company.name']
});

const statusNotifications = [
	{
		board_id: 'b-desk', board_name: 'Service Desk',
		statuses: [
			{ id: 'st-new', name: 'New', category: 'new', rules: [] },
			{ id: 'st-open', name: 'In progress', category: 'open', rules: [] },
			{ id: 'st-wait', name: 'Waiting on client', category: 'waiting_client', rules: [{ audience: 'contact', template_event: 'waiting_reminder' }, { audience: 'cc', template_event: 'waiting_reminder' }] },
			{ id: 'st-res', name: 'Resolved', category: 'resolved', rules: [{ audience: 'contact', template_event: 'resolved' }] },
			{ id: 'st-closed', name: 'Closed', category: 'closed', rules: [] }
		]
	}
];

const blocked = () => [
	{ id: 'bs-1', pattern: '*@bulk-mail.example', reason: 'Newsletters', created_by_name: 'Dana Admin', created_at: ago(60 * 24 * 12) },
	{ id: 'bs-2', pattern: 'noreply@scanner.example', reason: '', created_by_name: 'Terry Tech', created_at: ago(60 * 5) }
];

const preview = {
	subject: 'Update on Printer on the second floor prints blank pages [T-10401]',
	text: '',
	html: `<!doctype html><html><body style="margin:0;background:#f4f5f7"><div style="max-width:640px;margin:0 auto;padding:16px;font-family:Arial,sans-serif;font-size:14px;line-height:1.5;color:#1f2328"><p style="color:#8b949e;font-size:11px">##- Reply above this line to update the ticket -##</p><div style="background:#fff;border-top:4px solid #2563eb;border-radius:6px;padding:20px 24px"><p>Hello Ann,</p><p>A new drum is on its way and should arrive <strong>tomorrow</strong>.</p><p>Dana Admin<br>Northwind IT service desk</p></div><p style="color:#8b949e;font-size:12px;margin:16px 8px 0">Ticket T-10401: Printer on the second floor prints blank pages. Reply to this email to add to it.</p></div></body></html>`
};

type Ev = Record<string, unknown>;
const ev = (id: number, kind: string, mins: number, extra: Ev): Ev => ({
	id, kind, public: false, author_id: null, author_contact_id: null, author_kind: 'system', author_name: 'System', body: '', data: {}, created_at: ago(mins),
	email_status: null, email_error: null, email_to: null, ...extra
});
const dana = { author_id: 'u-1', author_kind: 'user', author_name: 'Dana Admin' };

/** The conversation of `/tickets/t-comms`. */
const commsEvents = (): Ev[] => [
	ev(1, 'created', 600, { public: true, author_contact_id: 'ct-ann', author_kind: 'contact', author_name: 'Ann Lopez', body: 'The scanner on floor 2 shows **E-14** and won’t feed:\n\n- tray 1 is empty\n- tray 2 jams after one page\n\n| Model | Serial |\n| --- | --- |\n| SC-400 | 88213 |', data: { format: 'md', from: 'ann@acme.example' } }),
	ev(2, 'change', 590, { ...dana, data: { field: 'assignee', from: null, to: 'Dana Admin' } }),
	ev(3, 'change', 589, { ...dana, data: { field: 'priority', from: 3, to: 2 } }),
	ev(4, 'change', 588, { ...dana, data: { field: 'status', from: 'New', to: 'In progress' } }),
	ev(5, 'note', 560, { ...dana, body: '@Terry Tech can you check the **pickup roller**? Part number in [the manual](https://support.example/sc400).', data: { format: 'md', mentions: ['u-2'], pinned: true, pinned_by: 'Dana Admin' } }),
	ev(6, 'reply', 540, { public: true, ...dana, body: 'Hi Ann, we’re ordering a new roller. Until then please use the scanner in reception.\n\nThanks,\nDana', data: { format: 'md', cc: ['it@acme.example'] }, email_status: 'sent', email_to: ['ann@acme.example'] }),
	ev(7, 'forward', 500, { ...dana, body: 'Can you ship a pickup roller for an SC-400 (serial 88213)?', data: { format: 'md', to: ['orders@parts.example'], cc: [], quoted: [1] }, email_status: 'sent', email_to: ['orders@parts.example'] }),
	ev(8, 'message', 380, { author_name: 'Parts Desk', body: 'Shipping today, tracking 1Z999.\n\nOn Tue, Dana Admin wrote:\n> Can you ship a pickup roller\n> for an SC-400?', data: { from: 'orders@parts.example', via: 'forward' } }),
	ev(9, 'message', 60, { public: true, author_contact_id: 'ct-ann', author_kind: 'contact', author_name: 'Ann Lopez', body: 'Thanks, reception works for now.\n\nOn Tue, Dana Admin wrote:\n> Hi Ann, we’re ordering a new roller.\n> Until then please use the scanner in reception.', data: { from: 'ann@acme.example' } })
];

/**
 * Answers this file's requests; undefined for the rest. `detail(id)` is mock.ts's ticket detail,
 * which the conversation ticket starts from.
 */
export function commsRoute(method: string, path: string, detail: (id: string) => Record<string, unknown>): unknown {
	if (method === 'POST' && path === '/settings/email/preview') return preview;
	if (method === 'POST' && path === '/settings/email/test') return { ok: true, to: 'dana@northwind.example' };
	if (method !== 'GET') return undefined;
	if (path === '/settings/email') return emailSettings();
	if (path === '/settings/email/status-notifications') return statusNotifications;
	if (path === '/settings/email/blocked-senders') return blocked();
	if (path === '/account/signature') return { signature: 'Dana\nNorthwind IT' };
	if (path === '/tickets/t-comms') {
		const base = detail('t-1');
		return {
			...base, id: 't-comms', number: 10407, subject: 'Scanner on floor 2 won’t feed', events: commsEvents(), attachments: [], cc: ['it@acme.example'],
			children: [], child_count: 0, open_children: 0,
			// Its own workspace, not the printer ticket's (t-1) it starts from.
			summary: 'Roller ordered from Parts Desk, ships today. Ann scans in reception meanwhile.', approval_state: 'none', links: [], merged: [],
			tags: [], has_attachments: false
		};
	}
	if (path === '/tickets/t-comms/checklist') return { identity_user: null, items: [] };
	return undefined;
}
