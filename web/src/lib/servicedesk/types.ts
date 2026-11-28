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

// T2: the ticket list as a workspace.

/** Who wrote a ticket's last public message. */
export type LastReplyBy = 'client' | 'us';

/** What the list adds to each ticket row (`Ticket` has the rest). */
export interface TicketListFields {
	tags: TicketTag[];
	has_attachments: boolean;
	/** Custom field values by field id. */
	custom_fields: Record<string, unknown>;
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
