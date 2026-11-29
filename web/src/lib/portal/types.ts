import type { Branding } from '#lib/branding.js';

export type StatusCategory = 'new' | 'open' | 'waiting_client' | 'waiting_vendor' | 'resolved' | 'closed';

export interface PortalContact {
	id: string;
	client_id: string;
	client_name: string;
	site_id: string | null;
	name: string;
	email: string;
	is_primary: boolean;
	portal_all_tickets: boolean;
}

export interface PortalMe {
	contact: PortalContact;
	company_name: string;
	welcome: string;
	devices: boolean;
	sees_all_tickets: boolean;
	has_password: boolean;
	totp_enabled: boolean;
	/** RMM_ATTACHMENT_MAX_MB: the largest file a message can carry. */
	attachment_max_mb?: number;
	/** The contact's client's branding over the instance's (older servers: absent). */
	branding?: Branding;
	/** Approvals waiting on this contact, and whether the request catalog has forms (T5; older servers: absent). */
	approvals_pending?: number;
	catalog?: boolean;
}

export interface PortalInfo {
	company_name: string;
	welcome: string;
	/** The instance's branding (a client's applies only after sign-in). */
	branding?: Branding;
}

export interface PortalTicket {
	id: string;
	number: number;
	subject: string;
	status_name: string;
	status_category: StatusCategory;
	/** The board's client-facing name for the status; '' = the portal's wording for the category (T5). */
	portal_label?: string;
	priority: number;
	contact_name: string | null;
	created_at: string;
	last_activity_at: string;
	merged_into: string | null;
}

export interface PortalEvent {
	id: number;
	kind: 'created' | 'reply' | 'message';
	author_kind: 'staff' | 'contact';
	author_name: string;
	body: string;
	/** 'md' when the body is Markdown. */
	format?: string | null;
	created_at: string;
}

export interface PortalAttachment {
	id: string;
	event_id: number | null;
	name: string;
	content_type: string;
	size: number;
	created_at: string;
}

export interface PortalField {
	name: string; label: string; description: string; kind: 'text' | 'number' | 'bool' | 'date' | 'select'; options: string[];
	value: string | number | boolean | null; editable: boolean;
}

export interface PortalApprovalStep {
	id: string; step: number; state: 'pending' | 'approved' | 'rejected'; comment: string; waiting: boolean; asked_at: string | null; decided_at: string | null;
}

export interface PortalTicketDetail extends PortalTicket {
	events: PortalEvent[];
	attachments: PortalAttachment[];
	merged_into_number: number | null;
	// T5
	resolved_at?: string | null;
	cc?: string[];
	can_edit_cc?: boolean;
	fields?: PortalField[];
	approval_state?: 'none' | 'pending' | 'approved' | 'rejected';
	approvals?: PortalApprovalStep[];
	csat?: { rating: 'good' | 'bad' | null; comment: string; answered_at: string | null } | null;
	can_rate?: boolean;
	reopen_until?: string | null;
	can_reopen?: boolean;
}

/** An approval waiting on the signed-in contact. */
export interface PortalApproval {
	id: string; step: number; asked_at: string; ticket_id: string; number: number; subject: string; description: string; format: string | null;
	requested_by: string;
	/** The contact may open the request itself. */
	can_open: boolean;
}

export interface CatalogQuestion {
	id: string; label: string; help: string; kind: 'text' | 'long' | 'number' | 'date' | 'select' | 'checkbox' | 'file'; required: boolean; options: string[];
}
export interface CatalogForm { id: string; name: string; description: string; icon: string; questions: CatalogQuestion[] }

export interface KbSummary {
	id: string;
	title: string;
	category: string;
	excerpt: string;
	updated_at: string;
}

export interface KbArticle {
	id: string;
	title: string;
	category: string;
	body: string;
	updated_at: string;
}

export interface PortalDevice {
	id: string;
	hostname: string;
	site_name: string;
	os_name: string;
	os_version: string;
	online: boolean;
	last_seen_at: string | null;
	missing_patches: number;
	reboot_pending: boolean;
}

export interface TotpSetup {
	secret: string;
	otpauth_uri: string;
	qr_svg: string;
}

export interface Survey {
	number: number;
	subject: string;
	rating: 'good' | 'bad' | null;
	comment: string;
	company_name: string;
}
