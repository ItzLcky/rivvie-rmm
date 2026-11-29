/**
 * Conversation helpers shared by the timeline and the composer (T1): the timeline's "Email
 * this to someone" hands entries to the composer here, and drafts are kept per ticket.
 */

export type ComposeMode = 'reply' | 'note' | 'resolution' | 'forward';

/** Requests from the timeline to the composer. `seq` changes on each request. */
export const composerBus = $state<{ quote: number[]; mode: ComposeMode | null; seq: number; insert: string }>({ quote: [], mode: null, seq: 0, insert: '' });

/** A Markdown link to a public article, as the client opens it in the portal. */
export const articleLink = (a: { id: string; title: string }) => `[${a.title.replace(/[[\]]/g, '')}](/portal/kb/${a.id})`;

/** Puts text into the composer at the caret (T5: an article from the ticket's suggestions). */
export function insertIntoComposer(text: string) {
	composerBus.insert = text;
	composerBus.seq++;
}

/** Opens the composer's "Email someone" mode with this entry quoted. */
export function forwardEvent(id: number) {
	if (!composerBus.quote.includes(id)) composerBus.quote.push(id);
	composerBus.mode = 'forward';
	composerBus.seq++;
}

export interface Draft {
	mode: ComposeMode;
	body: string;
}

const key = (ticketId: string) => `ticket-draft:${ticketId}`;

/** The unsent text for a ticket, if any (browser storage may be unavailable: then none). */
export function loadDraft(ticketId: string): Draft | null {
	try {
		const raw = localStorage.getItem(key(ticketId));
		const d = raw ? (JSON.parse(raw) as Draft) : null;
		return d && typeof d.body === 'string' ? d : null;
	} catch {
		return null;
	}
}

export function saveDraft(ticketId: string, d: Draft) {
	try {
		if (d.body.trim()) localStorage.setItem(key(ticketId), JSON.stringify(d));
		else localStorage.removeItem(key(ticketId));
	} catch {
		/* private mode or full: drafts just aren't kept */
	}
}

export function clearDraft(ticketId: string) {
	try {
		localStorage.removeItem(key(ticketId));
	} catch {
		/* nothing kept */
	}
}

/** A plain address check for the CC and vendor fields; the server has the final say. */
export const looksLikeEmail = (s: string) => /^[^\s@<>(),;"]+@[^\s@<>(),;"]+\.[^\s@<>(),;"]+$/.test(s.trim());

/** Notes can be corrected this long after they're written (the server checks too). */
export const EDIT_MINUTES = 15;
