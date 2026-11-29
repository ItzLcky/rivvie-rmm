/**
 * Service desk types added by the ticketing revamp (docs/design/ticketing-revamp.md). Re-exported
 * from `#lib/types.js`; later tracks add theirs here rather than to that file.
 */
import type { FieldKind, Priority, StatusCategory } from '#lib/types.js';

/** A node of the category tree (category › subcategory › item), flat with its parent. */
export interface TicketCategory {
	id: string;
	parent_id: string | null;
	name: string;
	/** 1-3. */
	depth: number;
	position: number;
	/** Boards it may be used on; empty for every board. */
	board_ids: string[];
	default_priority: Priority | null;
	default_team_id: string | null;
	archived: boolean;
}

/** Billing override on a ticket's time. */
export type TicketBilling = 'default' | 'billable' | 'no_charge';

export interface TicketPerson { id: string; name: string }

/** A child ticket as listed on its parent. */
export interface TicketChild {
	id: string; number: number; subject: string; status_name: string; status_category: StatusCategory;
	assignee_name: string | null;
}

/** The status options a board's editor sets. */
export interface StatusOptions {
	portal_label: string;
	color: string;
	sla_pause: boolean;
	is_default: boolean;
	require_resolution: boolean;
	require_time: boolean;
}

export interface BoardOptions {
	auto_close_days: number | null;
	waiting_remind_days: number | null;
	waiting_reminders: number;
	waiting_close: boolean;
	mailbox_id: string | null;
	archived: boolean;
	/** Only admins and the teams and people in `access` see its tickets (T6). Older servers: absent. */
	restricted?: boolean;
	access?: BoardAccess;
}

/** Who besides admins may see a restricted board's tickets. */
export interface BoardAccess {
	team_ids: string[];
	user_ids: string[];
}

export interface TypeOptions {
	description: string;
	default_board_id: string | null;
	default_priority: Priority | null;
	template_id: string | null;
	portal_visible: boolean;
	requires_approval: boolean;
	archived: boolean;
}

export interface TicketTag { id: string; name: string; color: string }

// T3: workflow and automation (rules, pools, transitions, recurring tickets, approvals).

export type RuleTrigger = 'created' | 'updated' | 'client_replied' | 'staff_replied' | 'email_received' | 'time' | 'approval_decided';
export type RuleTimeKind = 'in_status' | 'no_staff_reply' | 'no_client_reply' | 'due_in' | 'sla_percent' | 'unassigned';

export interface RuleCondition { field: string; op: string; value?: unknown; name?: string }
export interface RuleGroup { match: 'all' | 'any'; items: (RuleCondition | RuleGroup)[] }
export interface RuleTimeConfig { kind: RuleTimeKind; minutes?: number; percent?: number; business?: boolean; calendar_id?: string | null }

/** One action; `type` picks the fields that apply. */
export interface RuleAction {
	type: string;
	board_id?: string; status_id?: string; type_id?: string | null; category_id?: string | null; priority?: number; step?: number;
	user_id?: string | null; team_id?: string | null; hours?: number; business?: boolean; tag_ids?: string[]; name?: string; value?: unknown;
	pool_id?: string; user_ids?: string[]; body?: string; to?: string; address?: string; subject?: string; channel_id?: string; message?: string;
	policy_id?: string; template_id?: string; subscription_id?: string;
	/** send_mail: an email template event (`waiting_reminder`…); empty: the subject and body here. */
	template?: string;
}

export interface TicketRule {
	id: string; name: string; description: string; enabled: boolean; position: number; trigger: RuleTrigger;
	trigger_config: { fields?: string[] } & Partial<RuleTimeConfig>; conditions: RuleGroup; actions: RuleAction[]; stop: boolean;
	board_ids: string[]; created_by_name: string | null; created_at: string; updated_at: string; runs: number; failures: number; last_run_at: string | null;
}

export interface RuleRun { id: number; ticket_id: string | null; ticket_number: number | null; trigger: string; at: string; ok: boolean; did: string[]; error: string | null }

export interface AssignmentPool {
	id: string; name: string; team_id: string | null; team_name: string | null; method: 'round_robin' | 'least_open' | 'on_call';
	schedule_id: string | null; skip_away: boolean; max_open: number | null; board_ids: string[]; last_user_id: string | null;
	members: { id: string; name: string; open: number; away_until: string | null }[];
}

/** `/tickets/meta`'s `workflow`: a board missing from `transitions` allows any move. */
export interface TicketWorkflow { transitions: Record<string, Record<string, string[]>>; approval_holds: string[] }

export interface TicketSchedule {
	id: string; name: string; enabled: boolean; template_id: string | null; template_name: string | null; subject: string; body: string;
	client_id: string; client_name: string; site_id: string | null; contact_id: string | null; contact_name: string | null;
	board_id: string | null; board_name: string | null; type_id: string | null; category_id: string | null; priority: Priority | null;
	assignee_id: string | null; assignee_name: string | null; pool_id: string | null; pool_name: string | null; team_id: string | null;
	cron: string; timezone: string; lead_minutes: number; next_run_at: string | null; last_run_at: string | null;
	last_ticket_id: string | null; last_ticket_number: number | null; from_ticket_id: string | null; created_by_name: string | null; updated_at: string;
}

export type ApprovalState = 'pending' | 'approved' | 'rejected' | 'cancelled';
export interface TicketApproval {
	id: string; step: number; approver_kind: 'user' | 'contact' | 'primary_contact'; user_id: string | null; contact_id: string | null;
	approver_name: string; approver_email: string; state: ApprovalState; comment: string; requested_by_name: string | null;
	requested_at: string; asked_at: string | null; decided_at: string | null; decided_by_name: string;
}
export interface TicketApprovals { state: 'none' | 'pending' | 'approved' | 'rejected'; waiting: boolean; approvals: TicketApproval[] }
// T2: the ticket list as a workspace.

/** Who wrote a ticket's last public message. */
export type LastReplyBy = 'client' | 'us';

/** What the list adds to each ticket row (`Ticket` has the rest). */
export interface TicketListFields {
	tags: TicketTag[];
	has_attachments: boolean;
	/** Custom field values by field id. (The detail's `custom_fields` lists them with their definitions.) */
	field_values: Record<string, unknown>;
	/** The client wrote since the owner last looked. List, kanban and export only. */
	unread?: boolean;
	last_reply_by?: LastReplyBy | null;
	last_reply_at?: string | null;
}

/** `/tickets/summary`: each built-in view's count, and each board's open tickets. */
export interface TicketViewCounts {
	open: number; mine: number; unassigned: number; triage: number; waiting: number; team: number; breached: number;
	snoozed?: number; following?: number; due_soon?: number; recent?: number;
	boards?: Record<string, number>;
}

/** A group of the list (`/tickets/groups`). */
export interface TicketGroup { value: string; label: string; count: number }

export interface KanbanStatus {
	id: string; name: string; category: import('#lib/types.js').StatusCategory; color: string; position: number;
	require_resolution: boolean; require_time: boolean;
}
export interface KanbanColumn<T> {
	status: KanbanStatus;
	items: T[]; next: string | null; prev: string | null; total: number; total_exact: boolean;
}
export interface Kanban<T> { board: { id: string; name: string }; columns: KanbanColumn<T>[] }

/** What a saved view adds for the ticket list. */
export interface SavedViewOrder { column_order?: string[] | null; position?: number; is_default?: boolean }
export interface SavedViewDefault { view?: TicketSavedView; builtin?: string }
/** A row of the ticket list. */
export type ListTicket = import('#lib/types.js').Ticket & Partial<TicketListFields>;
/** A saved view of the ticket list. */
export type TicketSavedView = import('#lib/types.js').SavedView & SavedViewOrder;
// T1: conversation and email (templates, status mail, blocked senders, the composer).

/** Who an email template is written for: the client side (threaded on the ticket) or one technician. */
export type TemplateReader = 'client' | 'staff';

export interface EmailTemplate {
	event: string;
	label: string;
	reader: TemplateReader;
	subject: string;
	body_md: string;
	enabled: boolean;
	/** Edited; false: the built-in wording. */
	customized: boolean;
	default_subject: string;
	default_body: string;
	/** Variables this template has beyond the common ones. */
	extra: string[];
	updated_at: string | null;
}

export interface EmailOptions {
	/** Markdown, used when a technician has no signature of their own. */
	email_signature: string;
	/** Drop signatures and disclaimers from inbound mail. */
	email_trim_signatures: boolean;
	/** Quote the conversation so far under a reply. */
	email_history: boolean;
}

export interface EmailSettings {
	options: EmailOptions;
	templates: EmailTemplate[];
	common_vars: string[];
}

export interface EmailPreview { subject: string; text: string; html: string }

export type StatusAudience = 'contact' | 'cc' | 'owner' | 'resources' | 'team' | 'followers';
export interface StatusRule { audience: StatusAudience; template_event: string }
export interface StatusNotifications {
	board_id: string;
	board_name: string;
	statuses: { id: string; name: string; category: StatusCategory; rules: StatusRule[] }[];
}

export interface BlockedSender { id: string; pattern: string; reason: string; created_by_name: string | null; created_at: string }

/** What `POST /tickets/{id}/events` answers. */
export interface EventSent { id: number; emailed: boolean; to?: string[]; cc?: string[]; children: number }
// T4: the ticket workspace (custom fields, links, alert notes, context, presence).

export type RequiredOn = 'never' | 'create' | 'resolve';

/** How a ticket custom field is scoped: boards and types (empty: all), when it's required, the portal. */
export interface TicketFieldScope {
	board_ids: string[];
	type_ids: string[];
	required_on: RequiredOn;
	portal_visible: boolean;
	portal_editable: boolean;
}

/** A ticket custom field definition, as `/tickets/meta` lists them (`custom_fields`). */
export interface TicketFieldDef extends TicketFieldScope {
	id: string; entity: 'ticket'; name: string; label: string; description: string; kind: FieldKind; options: string[]; position: number;
}

/** A ticket's custom field with its value. `applies` is false when the board or type moved out of its scope. */
export interface TicketFieldValue {
	field_id: string; name: string; label: string; description: string; kind: FieldKind; options: string[];
	required_on: RequiredOn; portal_visible: boolean; portal_editable: boolean; applies: boolean;
	value: string | number | boolean | null; updated_at: string | null; updated_by_name: string | null;
}

export type TicketLinkKind = 'related' | 'duplicate' | 'caused_by' | 'blocks';
/** A linked ticket; `label` reads from this ticket's side ("Blocked by"). */
export interface TicketLink {
	id: string; number: number; subject: string; status_name: string; status_category: StatusCategory; kind: TicketLinkKind; outgoing: boolean; label: string;
}

export type AlertSeverity = 'info' | 'warning' | 'danger';
export interface ClientAlertNote {
	id: string; client_id: string; body: string; severity: AlertSeverity; show_on_tickets: boolean; created_by_name: string | null;
	created_at: string; updated_at: string;
}

export interface TicketContactCard {
	id: string; name: string; email: string; phone: string; job_title: string; vip: boolean; is_primary: boolean;
	portal_enabled: boolean; portal_last_login_at: string | null;
}
export interface TicketClientCard { id: string; name: string; billing_address: string; sla_policy_name: string | null }

/** What the ticket page adds to the detail. */
export interface TicketWorkspace {
	/** Internal state of play, pinned above the conversation. */
	summary: string;
	custom_fields: TicketFieldValue[];
	links: TicketLink[];
	merged: { id: string; number: number; subject: string; merged_at: string }[];
	alerts: { id: string; title: string; severity: string; resolved: boolean; hostname: string | null; opened_at: string }[];
	alert_notes: Pick<ClientAlertNote, 'id' | 'body' | 'severity'>[];
	contact: TicketContactCard | null;
	client: TicketClientCard | null;
	/** From the ticket row, as in the list. */
	tags: TicketTag[];
	/** The latest approval chain's state (T3). */
	approval_state: TicketApprovals['state'];
}

/** A ticket in a short list (the contact's others, the same device's). */
export interface BriefTicket {
	id: string; number: number; subject: string; status_name: string; status_category: StatusCategory; priority: Priority;
	assignee_name: string | null; created_at: string; updated_at: string; resolved_at: string | null;
}

/** A device that's probably the contact's, and why. */
export interface DeviceSuggestion {
	id: string; hostname: string; site_name: string; os_name: string; last_seen: string | null; online: boolean;
	by_mdm: boolean; by_login: string | null; on_tickets: number; linked: boolean;
}

export interface TicketContext {
	contact_open: BriefTicket[];
	contact_closed: BriefTicket[];
	devices: DeviceSuggestion[];
	device_tickets: BriefTicket[];
}

export interface PresenceViewer { user_id: string; name: string; state: 'viewing' | 'replying'; since: string }

export interface DuplicateTicket {
	id: string; number: number; subject: string; status_name: string; status_category: StatusCategory; contact_name: string | null;
	created_at: string; same_contact: boolean; score: number;
}

// T5
/** A question on a request form. */
export type RequestQuestionKind = 'text' | 'long' | 'number' | 'date' | 'select' | 'checkbox' | 'file';
export interface RequestQuestion {
	id: string; position: number; label: string; help: string; kind: RequestQuestionKind; options: string[]; required: boolean;
	/** The ticket custom field the answer goes into; null: appended to the description. */
	field_id: string | null; field_label: string | null;
}
/** A card in the portal's request catalog, with its form. */
export interface RequestForm {
	id: string; name: string; description: string; icon: string;
	type_id: string | null; type_name: string | null; category_id: string | null; category_name: string | null;
	board_id: string | null; board_name: string | null; template_id: string | null; template_name: string | null;
	/** Empty: every client. */
	client_ids: string[]; position: number; enabled: boolean; questions: RequestQuestion[];
	/** Requests made with it. */
	used: number; updated_at: string;
}

/** An article suggested on a ticket. */
export interface KbSuggestion { id: string; title: string; category: string; public: boolean; excerpt: string; uses: number; used_here: boolean }

export interface DeskAgeing { under_1d: number; '1_3d': number; '3_7d': number; '7_30d': number; over_30d: number }
export interface Attainment { met: number; total: number; pct: number | null }
/** `/tickets/dashboard`: the open queue now, and the last days. */
export interface DeskDashboard {
	generated_at: string; today: string;
	open: number; unassigned: number; breaching: number; due_today: number; waiting_client: number;
	ageing: DeskAgeing;
	by_status: { name: string; category: StatusCategory; count: number }[];
	by_board: { id: string; name: string; open: number; unassigned: number; breaching: number }[];
	technicians: { id: string; name: string; open: number; due_today: number; breaching: number }[];
	waiting: { id: string; number: number; subject: string; client_name: string | null; since: string }[];
	daily: { day: string; opened: number; resolved: number }[];
	sla: { respond: Attainment; resolve: Attainment };
	csat: { good: number; bad: number; pct: number | null };
}

export interface Percentiles { p50: number | null; p75: number | null; p90: number | null }
export interface TicketBreakdownRow { name: string; opened: number; resolved: number; reopened: number; median_resolution_mins: number | null }
/** `/reports/tickets`: ticket analysis. */
export interface TicketAnalysis {
	from: string; to: string; opened: number; resolved: number;
	reopen: { reopened: number; resolved: number; pct: number | null };
	fcr: { count: number; eligible: number; pct: number | null };
	first_response_mins: Percentiles; resolution_mins: Percentiles;
	by_category: TicketBreakdownRow[]; by_type: TicketBreakdownRow[];
	ageing: ({ name: string; open: number } & DeskAgeing)[];
	technicians: {
		name: string; opened: number; resolved: number; open_now: number; median_first_response_mins: number | null; median_resolution_mins: number | null;
		fcr: number; fcr_eligible: number; reopened: number; sla_met: number; sla_total: number; csat_good: number; csat_bad: number; minutes_logged: number;
	}[];
	top_contacts: { name: string; client_name: string; tickets: number; open_now: number }[];
	top_devices: { hostname: string; client_name: string; tickets: number }[];
}
