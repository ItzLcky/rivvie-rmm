/**
 * Ticket rules, transitions and approvals (docs/design/ticketing-revamp.md, T3): labels for the
 * rule editor, and the helpers the ticket page uses.
 */
import type { RuleAction, RuleCondition, RuleGroup, RuleTimeKind, RuleTrigger, TicketWorkflow } from './types.js';

export const triggerLabels: Record<RuleTrigger, string> = {
	created: 'A ticket is opened',
	updated: 'A ticket is changed',
	client_replied: 'The client replies',
	staff_replied: 'A technician replies',
	email_received: 'Mail arrives (before it is filed)',
	time: 'Time passes',
	approval_decided: 'An approval is decided'
};

export const timeLabels: Record<RuleTimeKind, string> = {
	in_status: 'In the same status for',
	no_staff_reply: 'No reply from us for',
	no_client_reply: 'No reply from the client for',
	due_in: 'Due date is within',
	sla_percent: 'Time to resolve used',
	unassigned: 'Unassigned for'
};

/** The `change` fields an "updated" rule can wait for, with their labels. */
export const changeFieldLabels: Record<string, string> = {
	status: 'Status', priority: 'Priority', assignee: 'Owner', board: 'Board', type: 'Type', category: 'Category', team: 'Team',
	due: 'Due date', client: 'Client', contact: 'Contact', subject: 'Subject', follow_up: 'Follow-up', contract: 'Contract'
};

export type ValueKind = 'board' | 'status' | 'status_category' | 'type' | 'category' | 'priority' | 'source' | 'client' | 'site' | 'contact'
	| 'user' | 'team' | 'mailbox' | 'bool' | 'text' | 'tag' | 'custom' | 'calendar' | 'approval';

export interface FieldDef { field: string; label: string; ops: string[]; kind: ValueKind }

const ID = ['is', 'is_not', 'set', 'not_set'];
const TEXT = ['contains', 'not_contains', 'is', 'starts_with', 'ends_with', 'matches', 'regex'];

/** What a condition can test. `in`/`not_in` are kept for stored rules; the editor writes `is` with a list. */
export const conditionFields: FieldDef[] = [
	{ field: 'board', label: 'Board', ops: ID, kind: 'board' },
	{ field: 'status', label: 'Status', ops: ID, kind: 'status' },
	{ field: 'status_category', label: 'Status category', ops: ['is', 'is_not'], kind: 'status_category' },
	{ field: 'priority', label: 'Priority', ops: ['is', 'is_not', 'lte', 'gte'], kind: 'priority' },
	{ field: 'type', label: 'Type', ops: ID, kind: 'type' },
	{ field: 'category', label: 'Category', ops: ID, kind: 'category' },
	{ field: 'source', label: 'Source', ops: ['is', 'is_not'], kind: 'source' },
	{ field: 'client', label: 'Client', ops: ID, kind: 'client' },
	{ field: 'contact_vip', label: 'Contact is VIP', ops: ['is'], kind: 'bool' },
	{ field: 'owner', label: 'Owner', ops: ID, kind: 'user' },
	{ field: 'team', label: 'Team', ops: ID, kind: 'team' },
	{ field: 'subject', label: 'Subject', ops: TEXT, kind: 'text' },
	{ field: 'body', label: 'Description or latest message', ops: TEXT, kind: 'text' },
	{ field: 'sender', label: 'Sender address', ops: TEXT, kind: 'text' },
	{ field: 'recipient', label: 'Sent to address', ops: TEXT, kind: 'text' },
	{ field: 'mailbox', label: 'Mailbox', ops: ID, kind: 'mailbox' },
	{ field: 'tag', label: 'Tags', ops: ['has', 'not_has'], kind: 'tag' },
	{ field: 'custom', label: 'Custom field', ops: ['is', 'is_not', 'contains', 'gte', 'lte', 'set', 'not_set'], kind: 'custom' },
	{ field: 'business_hours', label: 'Business hours', ops: ['in', 'out'], kind: 'calendar' },
	{ field: 'approval', label: 'Approval', ops: ['is', 'is_not'], kind: 'approval' }
];

export const opLabels: Record<string, string> = {
	is: 'is', is_not: 'is not', in: 'is one of', not_in: 'is none of', set: 'is set', not_set: 'is empty', gte: 'is at least', lte: 'is at most',
	contains: 'contains', not_contains: "doesn't contain", starts_with: 'starts with', ends_with: 'ends with', matches: 'matches (* and ?)',
	regex: 'matches the pattern', has: 'include', not_has: "don't include", out: 'outside', in_hours: 'inside'
};

/** Operators that take no value. */
export const noValue = (op: string) => op === 'set' || op === 'not_set';

export interface ActionDef { type: string; label: string; emailOnly?: boolean }
export const actionDefs: ActionDef[] = [
	{ type: 'set_status', label: 'Set the status' },
	{ type: 'set_priority', label: 'Set the priority' },
	{ type: 'set_owner', label: 'Assign to' },
	{ type: 'assign_pool', label: 'Assign from a pool' },
	{ type: 'set_team', label: 'Set the team' },
	{ type: 'set_board', label: 'Move to a board' },
	{ type: 'set_type', label: 'Set the type' },
	{ type: 'set_category', label: 'Set the category' },
	{ type: 'set_due', label: 'Set the due date' },
	{ type: 'add_tags', label: 'Add tags' },
	{ type: 'set_field', label: 'Set a custom field' },
	{ type: 'add_resources', label: 'Add technicians' },
	{ type: 'add_followers', label: 'Add followers' },
	{ type: 'add_note', label: 'Add an internal note' },
	{ type: 'send_mail', label: 'Send an email' },
	{ type: 'notify_channel', label: 'Notify a channel' },
	{ type: 'page_oncall', label: 'Page on-call' },
	{ type: 'apply_template', label: 'Add a checklist' },
	{ type: 'create_child', label: 'Open a child ticket' },
	{ type: 'link_agents', label: 'Link devices named in the subject' },
	{ type: 'webhook', label: 'Call a webhook' },
	{ type: 'triage', label: 'File to triage', emailOnly: true },
	{ type: 'drop', label: "Don't file it", emailOnly: true }
];
export const actionLabel = (t: string) => actionDefs.find((a) => a.type === t)?.label ?? t;

export const isGroup = (i: RuleCondition | RuleGroup): i is RuleGroup => 'items' in i;

/** A fresh action of `type` with the fields it needs. */
export function newAction(type: string): RuleAction {
	switch (type) {
		case 'set_priority': return { type, priority: 2 };
		case 'set_due': return { type, hours: 24, business: false };
		case 'add_tags': return { type, tag_ids: [] };
		case 'add_resources': case 'add_followers': return { type, user_ids: [] };
		case 'add_note': return { type, body: '' };
		case 'send_mail': return { type, to: 'owner', address: '', subject: '{{ticket.number}} {{ticket.subject}}', body: '' };
		case 'notify_channel': return { type, message: '' };
		case 'create_child': return { type, subject: '', body: '' };
		case 'set_field': return { type, name: '', value: '' };
		case 'set_owner': case 'set_type': case 'set_category': case 'set_team': return { type, [type === 'set_owner' ? 'user_id' : type.replace('set_', '') + '_id']: null };
		default: return { type };
	}
}

/**
 * The statuses a ticket in `from` may move to on `board`: all of them when the board has no
 * transitions (or for admins), else the allowed ones. `from` itself is always included.
 */
export function allowedStatuses<S extends { id: string }>(workflow: TicketWorkflow | undefined, board: string, from: string, statuses: S[], admin = false): S[] {
	const moves = workflow?.transitions[board];
	if (!moves || admin) return statuses;
	const to = moves[from] ?? [];
	return statuses.filter((s) => s.id === from || to.includes(s.id));
}
