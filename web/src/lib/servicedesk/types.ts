/**
 * Service desk types added by the ticketing revamp (docs/design/ticketing-revamp.md). Re-exported
 * from `#lib/types.js`; later tracks add theirs here rather than to that file.
 */
import type { Priority, StatusCategory } from '#lib/types.js';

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
