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
