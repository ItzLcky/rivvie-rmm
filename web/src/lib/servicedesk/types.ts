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
	tags: TicketTag[];
	/** The statuses the ticket may move to (board transitions, T3). Absent or null: any. */
	allowed_status_ids?: string[] | null;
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
