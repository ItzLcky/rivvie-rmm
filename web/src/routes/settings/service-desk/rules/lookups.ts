import { api } from '#lib/api.js';
import { categories as statusCategories, priorities, sourceLabels, ticketMeta } from '#lib/servicedesk/tickets.svelte.js';
import type { ComboItem } from '#lib/ui/Combobox.svelte';
import type { AssignmentPool, EmailSettings, TicketMeta } from '#lib/types.js';

/** Everything the rule editor offers in its pickers. */
export interface Lookups {
	meta: TicketMeta;
	boards: ComboItem[];
	statuses: ComboItem[];
	types: ComboItem[];
	categories: ComboItem[];
	clients: ComboItem[];
	users: ComboItem[];
	teams: ComboItem[];
	mailboxes: ComboItem[];
	tags: ComboItem[];
	pools: ComboItem[];
	channels: ComboItem[];
	policies: ComboItem[];
	templates: ComboItem[];
	/** The email templates (Settings › Email), by event. */
	emailTemplates: ComboItem[];
	webhooks: ComboItem[];
	calendars: ComboItem[];
	priorities: ComboItem[];
	statusCategories: ComboItem[];
	sources: ComboItem[];
}

const items = <T extends { id: string; name: string }>(list: T[] | undefined, hint?: (t: T) => string | undefined): ComboItem[] =>
	(list ?? []).map((x) => ({ value: x.id, label: x.name, hint: hint?.(x) }));
/** A list that may not load (a permission the person lacks): empty instead. */
const maybe = <T>(p: Promise<T>, empty: T) => p.catch(() => empty);

export async function loadLookups(): Promise<Lookups> {
	type Named = { id: string; name: string };
	const [meta, clients, mailboxes, pools, channels, policies, templates, webhooks, calendars, email] = await Promise.all([
		ticketMeta(true),
		maybe(api.get<Named[]>('/clients'), []),
		maybe(api.get<(Named & { address: string })[]>('/mailboxes'), []),
		maybe(api.get<AssignmentPool[]>('/assignment-pools'), []),
		maybe(api.get<Named[]>('/notification-channels'), []),
		maybe(api.get<Named[]>('/oncall/escalation-policies'), []),
		maybe(api.get<Named[]>('/ticket-templates'), []),
		maybe(api.get<{ webhooks: Named[] }>('/webhooks'), { webhooks: [] }),
		maybe(api.get<Named[]>('/sla/calendars'), []),
		maybe(api.get<EmailSettings>('/settings/email'), null)
	]);
	const cats = meta.categories ?? [];
	const path = (id: string): string => {
		const c = cats.find((x) => x.id === id);
		return c ? (c.parent_id ? `${path(c.parent_id)} › ${c.name}` : c.name) : '';
	};
	return {
		meta,
		boards: items(meta.boards),
		statuses: meta.boards.flatMap((b) => b.statuses.map((s) => ({ value: s.id, label: s.name, hint: b.name }))),
		types: items(meta.types),
		categories: cats.filter((c) => !c.archived).map((c) => ({ value: c.id, label: path(c.id) })),
		clients: items(clients),
		users: items(meta.technicians, (t) => t.email),
		teams: items(meta.teams),
		mailboxes: items(mailboxes, (m) => m.address),
		tags: items(meta.tags),
		pools: items(pools),
		channels: items(channels),
		policies: items(policies),
		templates: items(templates),
		emailTemplates: (email?.templates ?? []).map((t) => ({ value: t.event, label: t.label, hint: t.reader === 'staff' ? 'Staff' : undefined })),
		webhooks: items(webhooks.webhooks),
		calendars: items(calendars),
		priorities: priorities.map((p) => ({ value: String(p.value), label: p.label })),
		statusCategories: statusCategories.map((c) => ({ value: c.value, label: c.label })),
		sources: Object.entries(sourceLabels).map(([value, label]) => ({ value, label }))
	};
}
