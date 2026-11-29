/**
 * Ticket Markdown (docs/design/ticketing-revamp.md, T1): what replies and notes are written in
 * (`data.format === 'md'`). The same markdown-it setup as the documentation feature (raw HTML
 * never rendered), with the ticket's rules:
 *
 * - links: http(s), mailto, tel and paths on this site only;
 * - images: only this ticket's own attachments (`/api/tickets/<ticket>/attachments/<id>`);
 *   anything else shows its alt text;
 * - `#10423` links to that ticket, and `@Name` of a mentioned technician is highlighted.
 *
 * With `portal: true` (the client portal, T5) images point at the portal's own attachment
 * route and neither ticket references nor mentions are marked up.
 *
 * The output is safe for `{@html}`.
 */
import MarkdownIt from 'markdown-it';
import type { Token } from 'markdown-it';
import { webUrl } from '#lib/docs/markdown.js';

const SCHEME = /^([a-z][a-z0-9+.-]*):/i;
const SAFE = new Set(['http', 'https', 'mailto', 'tel']);
const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';

export function safeTicketLink(url: string): boolean {
	const s = url.trim();
	const m = SCHEME.exec(s);
	if (m) return SAFE.has(m[1].toLowerCase());
	return !s.startsWith('//') && !s.startsWith('\\');
}

/** The attachment id when `src` is one of this ticket's attachments. */
export function ownAttachment(src: string, ticketId: string): string | null {
	const m = new RegExp(`^/api/tickets/(${UUID})/attachments/(${UUID})(?:\\?inline=1)?$`, 'i').exec(src.trim());
	return m && m[1].toLowerCase() === ticketId.toLowerCase() ? m[2].toLowerCase() : null;
}

export interface RenderEnv {
	[key: string]: unknown;
	ticketId: string;
	/** Names of the technicians the entry mentions. */
	mentions?: string[];
	/** Rendering for the client portal. */
	portal?: boolean;
}

const md = new MarkdownIt({ html: false, linkify: true, breaks: true, typographer: false });
md.validateLink = safeTicketLink;
const esc = md.utils.escapeHtml;

// Wide tables scroll inside the entry instead of widening the page.
md.renderer.rules.table_open = () => '<div class="doc-table" tabindex="0" role="region" aria-label="Table"><table>\n';
md.renderer.rules.table_close = () => '</table></div>\n';

md.renderer.rules.link_open = (tokens, idx, options, _env, self) => {
	const t = tokens[idx];
	const href = String(t.attrGet('href') ?? '');
	if (/^https?:/i.test(href)) {
		t.attrSet('target', '_blank');
		t.attrSet('rel', 'noopener noreferrer');
	}
	return self.renderToken(tokens, idx, options);
};

md.renderer.rules.image = (tokens, idx, options, env, self) => {
	const t = tokens[idx];
	const src = String(t.attrGet('src') ?? '');
	const alt = self.renderInlineAsText(t.children ?? [], options, env);
	const ticketId = String((env as RenderEnv | undefined)?.ticketId ?? '');
	const id = ticketId ? ownAttachment(src, ticketId) : null;
	if (id) {
		const portal = (env as RenderEnv | undefined)?.portal;
		const href = portal ? `/api/portal/tickets/${ticketId}/attachments/${id}` : `/api/tickets/${ticketId}/attachments/${id}?inline=1`;
		return `<a href="${esc(href)}" target="_blank" rel="noopener" class="ticket-md-img"><img src="${esc(href)}" alt="${esc(alt)}" loading="lazy"></a>`;
	}
	const url = webUrl(src);
	return url ? `<a href="${esc(url)}" target="_blank" rel="noopener noreferrer">${esc(alt || 'Image')}</a>` : esc(alt);
};

// `#10423` → a link to the ticket; `@Name` of a mentioned technician → highlighted.
md.core.ruler.after('inline', 'ticket_refs', (state) => {
	const env = state.env as unknown as RenderEnv;
	if (env.portal) return;
	const names = (env.mentions ?? []).filter(Boolean).sort((a, b) => b.length - a.length);
	const escRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
	const pattern = new RegExp(`(^|[\\s(])(#(\\d{4,9})\\b${names.length ? `|@(${names.map(escRe).join('|')})` : ''})`, 'g');
	for (const block of state.tokens) {
		if (block.type !== 'inline' || !block.children) continue;
		const out: Token[] = [];
		let inLink = 0;
		for (const tok of block.children) {
			if (tok.type === 'link_open') inLink++;
			if (tok.type === 'link_close') inLink--;
			if (tok.type !== 'text' || inLink > 0) {
				out.push(tok);
				continue;
			}
			const text = tok.content;
			let last = 0;
			pattern.lastIndex = 0;
			for (let m = pattern.exec(text); m; m = pattern.exec(text)) {
				const start = m.index + m[1].length;
				if (start > last) out.push(Object.assign(new state.Token('text', '', 0), { content: text.slice(last, start) }));
				if (m[3]) {
					const open = new state.Token('link_open', 'a', 1);
					open.attrs = [['href', `/tickets?q=T-${m[3]}`], ['class', 'ticket-ref']];
					out.push(open, Object.assign(new state.Token('text', '', 0), { content: `#${m[3]}` }), new state.Token('link_close', 'a', -1));
				} else {
					const open = new state.Token('mention_open', 'span', 1);
					out.push(open, Object.assign(new state.Token('text', '', 0), { content: `@${m[4]}` }), new state.Token('mention_close', 'span', -1));
				}
				last = start + m[2].length;
			}
			if (last === 0) out.push(tok);
			else if (last < text.length) out.push(Object.assign(new state.Token('text', '', 0), { content: text.slice(last) }));
		}
		block.children = out;
	}
});
md.renderer.rules.mention_open = () => '<span class="mention">';
md.renderer.rules.mention_close = () => '</span>';

/** Renders an entry's Markdown for the timeline (or the composer's preview). */
export function renderTicketMd(source: string, env: RenderEnv): string {
	return md.render(source, { ...env });
}

/**
 * A plain-text entry (inbound mail, or written before Markdown) split into what was written and
 * a trailing run of quoted lines (`>`) that the timeline folds away.
 */
export function splitQuoted(text: string): { main: string; quoted: string } {
	const lines = text.replace(/\r\n/g, '\n').split('\n');
	let i = lines.length;
	while (i > 0 && (lines[i - 1].trim().startsWith('>') || !lines[i - 1].trim())) i--;
	// The "On …, … wrote:" line that introduces the quote goes with it.
	let j = i;
	while (j > 0 && !lines[j - 1].trim()) j--;
	if (j > 0 && /(wrote|schrieb|a écrit)\s*:\s*$/i.test(lines[j - 1])) i = j - 1;
	const quoted = lines.slice(i).join('\n').trim();
	// Only fold a real quote, and never everything.
	if (!quoted || i === 0 || !quoted.includes('\n')) return { main: text.trimEnd(), quoted: '' };
	return { main: lines.slice(0, i).join('\n').trimEnd(), quoted };
}

/** Markdown for an uploaded image, inserted at the caret. */
export const imageMarkdown = (ticketId: string, a: { id: string; name: string }) =>
	`![${a.name.replace(/[[\]\\]/g, '')}](/api/tickets/${ticketId}/attachments/${a.id}?inline=1)`;
