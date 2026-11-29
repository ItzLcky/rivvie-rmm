<script lang="ts">
	import {
		AlarmClock, ArrowRightLeft, BellRing, Ban, BookOpen, CircleCheck, Clock, FileText, Forward, Frown, GitMerge, Link2, Mail, MonitorUp, Paperclip, Pencil, Phone, Pin, PinOff, Play,
		Scissors, ShieldCheck, Smile, SquareTerminal, StickyNote, Timer, UserPlus, Workflow
	} from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { ago, bytes, cx, datetime } from '#lib/format.js';
	import { clients, loadClients } from '#lib/scope.svelte.js';
	import { hm } from '#lib/servicedesk/core.svelte.js';
	import { EDIT_MINUTES, forwardEvent } from '#lib/servicedesk/comms.svelte.js';
	import { renderTicketMd, splitQuoted } from '#lib/servicedesk/markdown.js';
	import { attachmentHref as href, isImage, priorityOf, sourceLabels, ticketMeta, ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { session } from '#lib/session.svelte.js';
	import { attempt, toast } from '#lib/toast.svelte.js';
	import type { TicketDetail, TicketEvent } from '#lib/types.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Menu, { type MenuItem } from '#lib/ui/Menu.svelte';
	import Modal from '#lib/ui/Modal.svelte';
	import JobBadge from '#lib/components/JobBadge.svelte';
	import '#lib/docs/doc.css';
	import '#lib/servicedesk/ticket-md.css';

	/**
	 * One timeline entry: a message card (request, reply, note, resolution, email to a third
	 * party) or a one-line system event. Markdown entries are rendered; plain ones keep their
	 * line breaks with quoted mail folded. Technicians get copy link, pin, email to someone,
	 * edit (their own note, for a while) and split; a triage request offers its sender actions.
	 * `compact`: shown again in the pinned list.
	 */
	let { e, t, tech, onsplit, compact = false }: { e: TicketEvent; t: TicketDetail; tech: boolean; onsplit: (e: TicketEvent) => void; compact?: boolean } = $props();

	const fieldLabels: Record<string, string> = {
		status: 'status', subject: 'subject', priority: 'priority', assignee: 'assignee', client: 'client', site: 'site',
		contact: 'contact', board: 'board', type: 'type', team: 'team', category: 'category', parent: 'parent ticket', due: 'due date',
		follow_up: 'follow-up', estimate: 'estimate', contract: 'contract', billing: 'billing', cc: 'CC', resources: 'resources',
		tags: 'tags', summary: 'internal summary'
	};
	const billingLabels: Record<string, string> = { default: 'as the work type says', billable: 'billable', no_charge: 'no charge' };
	function changeText(e: TicketEvent): string {
		const d = e.data as { field: string; from: unknown; to: unknown; custom_field?: string };
		const show = (v: unknown): string => {
			if (v === null || v === undefined || v === '' || (Array.isArray(v) && !v.length)) return 'none';
			if (typeof v === 'boolean') return v ? 'yes' : 'no';
			if (Array.isArray(v)) return v.join(', ');
			if (d.field === 'priority') return priorityOf(v as 1).short;
			if (d.field === 'due' || d.field === 'follow_up') return datetime(String(v));
			if (d.field === 'estimate') return hm(Number(v));
			if (d.field === 'billing') return billingLabels[String(v)] ?? String(v);
			if (d.field === 'parent') return ticketNumber(Number(v));
			return String(v);
		};
		if (d.field === 'assignee') return d.to ? `assigned it to ${d.to}` : `unassigned ${d.from ?? ''}`.trim();
		if (d.field === 'follow_up') return d.to ? `snoozed it until ${show(d.to)}` : 'cleared the snooze';
		// A custom field's change carries its label in `field` (and its name in `custom_field`).
		const label = d.custom_field ? `“${d.field}”` : (fieldLabels[d.field] ?? d.field.replaceAll('_', ' '));
		return `changed the ${label} from ${show(d.from)} to ${show(d.to)}`;
	}
	const conversational = (k: string) => k === 'created' || k === 'reply' || k === 'message' || k === 'note' || k === 'resolution' || k === 'forward';
	const files = $derived(t.attachments.filter((a) => a.event_id === e.id));
	const markdown = $derived(e.data.format === 'md');
	const vendor = $derived(e.kind === 'message' && e.data.via === 'forward');
	const internalCard = $derived(e.kind === 'note' || e.kind === 'forward' || vendor);

	// Names for highlighting @mentions.
	let names = $state<Record<string, string>>({});
	$effect(() => {
		if (Array.isArray(e.data.mentions) && e.data.mentions.length) ticketMeta().then((m) => (names = Object.fromEntries(m.technicians.map((x) => [x.id, x.name]))));
	});
	const mentionNames = $derived(Array.isArray(e.data.mentions) ? (e.data.mentions as string[]).map((id) => names[id]).filter(Boolean) : []);
	const html = $derived(markdown && e.body ? renderTicketMd(e.body, { ticketId: t.id, mentions: mentionNames }) : '');
	const plain = $derived(!markdown && e.body ? splitQuoted(e.body) : { main: '', quoted: '' });
	// Images shown in the text aren't listed again below it.
	const shown = $derived(files.filter((a) => !(markdown && e.body.includes(`/attachments/${a.id}`))));

	// --- actions -------------------------------------------------------------------------------
	const mine = $derived(e.author_id === session.user?.id);
	const editable = $derived(tech && mine && e.kind === 'note' && Date.now() - new Date(e.created_at).getTime() < EDIT_MINUTES * 60_000);
	let editing = $state(false);
	let draft = $state('');
	let saving = $state(false);
	async function saveEdit(ev: SubmitEvent) {
		ev.preventDefault();
		saving = true;
		if (await attempt(() => api.patch(`/tickets/${t.id}/events/${e.id}`, { body: draft }), 'Note updated.')) editing = false;
		saving = false;
	}
	async function copyLink() {
		const url = `${location.origin}/tickets/${t.id}#event-${e.id}`;
		try {
			await navigator.clipboard.writeText(url);
			toast.success('Link copied.');
		} catch {
			toast.error('Couldn’t copy the link.');
		}
	}
	const pinned = $derived(e.data.pinned === true);
	const pin = () => attempt(() => api.put(`/tickets/${t.id}/events/${e.id}/pin`, { pinned: !pinned }), pinned ? 'Unpinned.' : 'Pinned to the top.');
	const actions = $derived<MenuItem[]>([
		{ label: 'Copy link', icon: Link2, onSelect: copyLink },
		...(tech ? [{ label: pinned ? 'Unpin' : 'Pin to the top', icon: pinned ? PinOff : Pin, onSelect: () => void pin() }] : []),
		...(tech && e.body && !t.merged_into ? [{ label: 'Email this to someone', icon: Forward, onSelect: () => forwardEvent(e.id) }] : []),
		...(editable ? [{ label: 'Edit', icon: Pencil, onSelect: () => ((draft = e.body), (editing = true)) }] : []),
		...(tech && !t.merged_into && e.kind !== 'created' && !compact ? [{ label: 'Split into a new ticket', icon: Scissors, onSelect: () => onsplit(e) }] : [])
	]);

	// --- triage: the request's sender -------------------------------------------------------------
	const triage = $derived(tech && e.kind === 'created' && !t.client_id && !!t.requester_email && !compact);
	const domain = $derived(t.requester_email.split('@')[1] ?? '');
	const block = (whole: boolean) => attempt(() => api.post(`/tickets/${t.id}/block-sender`, { domain: whole }), whole ? `Mail from @${domain} is blocked.` : `Mail from ${t.requester_email} is blocked.`);
	let filing = $state(false);
	let fileClient = $state('');
	let fileName = $state('');
	let fileSaving = $state(false);
	function openFile() {
		loadClients();
		fileName = t.requester_name;
		fileClient = '';
		filing = true;
	}
	async function fileSender(ev: SubmitEvent) {
		ev.preventDefault();
		if (!fileClient) return;
		fileSaving = true;
		try {
			const r = await api.post<{ tickets: number }>(`/tickets/${t.id}/file-sender`, { client_id: fileClient, name: fileName });
			toast.success(r.tickets > 1 ? `Contact added; ${r.tickets} tickets filed under the client.` : 'Contact added and the ticket filed.');
			filing = false;
		} catch (err) {
			toast.error(err);
		} finally {
			fileSaving = false;
		}
	}
	const kindLabel = $derived(
		e.kind === 'note' ? 'Internal note' : e.kind === 'reply' ? 'Reply' : e.kind === 'resolution' ? 'Resolution' : e.kind === 'forward' ? 'Email' : 'Message'
	);
	const history = $derived(Array.isArray(e.data.history) ? (e.data.history as { body: string }[]) : []);
</script>

{#if conversational(e.kind)}
	<article
		class={cx(
			'card overflow-hidden',
			internalCard && 'border-warning/40 bg-warning-soft/40',
			e.kind === 'reply' && 'border-accent/30',
			e.kind === 'resolution' && 'border-success/40'
		)}
		aria-label="{kindLabel} from {e.author_name}"
	>
		<header class="flex flex-wrap items-center gap-x-2 gap-y-1 px-4 pt-3 text-sm">
			<span class="font-medium">{e.author_name}</span>
			<span class="text-muted text-xs">
				{#if e.kind === 'created'}opened the ticket{t.source !== 'dashboard' ? ` via ${sourceLabels[t.source]?.toLowerCase()}` : ''}{:else if e.kind === 'message'}wrote{#if e.data.from}{' by email'}{/if}{:else if e.kind === 'reply'}replied{#if e.data.from_parent}{` on ${ticketNumber(e.data.parent_number as number)}`}{/if}{:else if e.kind === 'resolution'}wrote the resolution{:else if e.kind === 'forward'}emailed {(e.data.to as string[] | undefined)?.join(', ')}{:else}added an internal note{/if}
			</span>
			{#if e.kind === 'note'}<Badge tone="warning" icon={StickyNote}>Internal</Badge>{/if}
			{#if e.kind === 'forward'}<Badge tone="warning" icon={Forward}>Internal</Badge>{/if}
			{#if vendor}<Badge tone="warning">Third party, internal</Badge>{/if}
			{#if e.kind === 'resolution'}<Badge tone="success" icon={CircleCheck}>Resolution</Badge>{#if !e.public}<Badge tone="warning">Internal</Badge>{/if}{/if}
			{#if pinned && !compact}<Badge tone="neutral" icon={Pin}>Pinned</Badge>{/if}
			{#if e.data.edited_at}<span class="text-muted text-xs" title="Edited {datetime(String(e.data.edited_at))}">(edited)</span>{/if}
			<time class="text-muted ml-auto text-xs" datetime={e.created_at} title={datetime(e.created_at)}>{ago(e.created_at)}</time>
			{#if !editing}
				<span class="-my-1 -mr-2"><Menu label="Actions for this entry" items={actions} /></span>
			{/if}
		</header>
		{#if editing}
			<form class="space-y-2 px-4 py-2" onsubmit={saveEdit}>
				<textarea class="control min-h-24 w-full text-sm" aria-label="Edit note" bind:value={draft}></textarea>
				<div class="flex justify-end gap-2">
					<Button size="sm" variant="ghost" onclick={() => (editing = false)}>Cancel</Button>
					<Button size="sm" variant="primary" type="submit" loading={saving} disabled={!draft.trim()}>Save</Button>
				</div>
			</form>
		{:else if markdown && e.body}
			<div class={cx('doc-prose ticket-md px-4 py-2 text-sm break-words', compact && 'line-clamp-4')}>{@html html}</div>
		{:else if e.body}
			<div class={cx('px-4 py-2 text-sm break-words whitespace-pre-wrap', compact && 'line-clamp-4')}>{plain.main}</div>
			{#if plain.quoted && !compact}
				<details class="px-4 pb-2 text-sm">
					<summary class="text-muted cursor-pointer text-xs">Show quoted text</summary>
					<div class="text-muted border-border mt-1 border-l-2 pl-3 break-words whitespace-pre-wrap">{plain.quoted}</div>
				</details>
			{/if}
		{:else if e.kind === 'created'}
			<p class="text-muted px-4 py-2 text-sm">No description.</p>
		{/if}
		{#if history.length && !compact && !editing}
			<details class="px-4 pb-2 text-xs">
				<summary class="text-muted cursor-pointer">Earlier {history.length === 1 ? 'version' : 'versions'}</summary>
				{#each history as h, i (i)}<div class="text-muted border-border mt-1 border-l-2 pl-3 whitespace-pre-wrap">{h.body}</div>{/each}
			</details>
		{/if}
		{#if shown.length && !compact}
			<ul class="flex flex-wrap gap-2 px-4 pb-3">
				{#each shown as a (a.id)}
					<li>
						{#if isImage(a)}
							<a href={href(t.id, a, true)} target="_blank" rel="noopener" class="border-border block overflow-hidden rounded-md border"><img src={href(t.id, a, true)} alt={a.name} class="h-24 max-w-48 object-cover" loading="lazy" /></a>
						{:else}
							<a href={href(t.id, a)} class="border-border hover:bg-hover inline-flex h-8 items-center gap-1.5 rounded-md border px-2 text-xs"><Paperclip class="size-3.5" />{a.name} <span class="text-muted">{bytes(a.size)}</span></a>
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
		{#if triage}
			<div class="flex flex-wrap items-center gap-2 px-4 pb-3">
				<span class="text-muted text-xs">From {t.requester_email}, not a known contact.</span>
				<Button size="sm" variant="secondary" icon={UserPlus} onclick={openFile}>File under a client</Button>
				<Menu
					label="Block this sender"
					align="start"
					items={[
						{ label: `Block ${t.requester_email}`, onSelect: () => void block(false) },
						{ label: `Block everyone at ${domain}`, onSelect: () => void block(true) }
					]}
				>
					{#snippet trigger(props)}<Button {...props} size="sm" variant="ghost" icon={Ban}>Block sender</Button>{/snippet}
				</Menu>
			</div>
		{/if}
		{#if (e.kind === 'reply' || e.kind === 'forward' || (e.kind === 'resolution' && e.public)) && !compact}
			<footer class="text-muted border-border flex flex-wrap items-center gap-2 border-t px-4 py-1.5 text-xs">
				<Mail class="size-3.5" aria-hidden="true" />
				{#if e.email_status}
					Emailed to {e.email_to?.join(', ')}{#if Array.isArray(e.data.cc) && e.data.cc.length}, copied to {(e.data.cc as string[]).join(', ')}{/if}{#if e.data.bcc_resources}, and the resources{/if}:
					<Badge tone={e.email_status === 'sent' ? 'success' : e.email_status === 'failed' ? 'danger' : 'neutral'}>{e.email_status === 'sent' ? 'Sent' : e.email_status === 'failed' ? 'Not sent' : 'Sending'}</Badge>
					{#if e.email_error && e.email_status !== 'sent'}<span class="text-danger">{e.email_error}</span>{/if}
				{:else if e.kind === 'resolution'}
					Not emailed.
				{:else}
					Not emailed: {e.kind === 'forward' ? 'no mail server' : 'the ticket has no contact address'}.
				{/if}
			</footer>
		{/if}
	</article>
	{#if filing}
		<Modal title="File under a client" description="Adds {t.requester_email} as a contact there and moves their other triage tickets too." onclose={() => (filing = false)}>
			<form id="file-sender-{e.id}" class="space-y-3" onsubmit={fileSender}>
				<Field label="Client" id="file-client-{e.id}">
					<Combobox id="file-client-{e.id}" bind:value={fileClient} items={clients.list.map((c) => ({ value: c.id, label: c.name }))} placeholder="Choose a client" />
				</Field>
				<Field label="Contact name" id="file-name-{e.id}">
					<Input id="file-name-{e.id}" bind:value={fileName} placeholder={t.requester_email} maxlength={200} />
				</Field>
			</form>
			{#snippet footer()}
				<Button variant="ghost" onclick={() => (filing = false)}>Cancel</Button>
				<Button variant="primary" type="submit" form="file-sender-{e.id}" loading={fileSaving} disabled={!fileClient}>File</Button>
			{/snippet}
		</Modal>
	{/if}
{:else}
	<div class="text-muted flex items-start gap-2 px-1 text-sm [&>svg]:mt-[3px] [&>span]:min-w-0 [&>span]:flex-1">
		{#if e.kind === 'change'}
			<ArrowRightLeft class="size-3.5 shrink-0" aria-hidden="true" />
			<span><span class="text-fg">{e.author_name}</span> {changeText(e)}</span>
		{:else if e.kind === 'alert'}
			<BellRing class="size-3.5 shrink-0" aria-hidden="true" />
			<span>
				{#if e.body}<span class="break-words whitespace-pre-wrap">{e.body.split('\n')[0]}</span>{:else}Opened by an alert.{/if}
				{#if e.data.alert_id}<a class="link ml-1" href="/alerts/{e.data.alert_id}">View alert</a>{/if}
			</span>
		{:else if e.kind === 'job'}
			<Play class="size-3.5 shrink-0" aria-hidden="true" />
			{#if e.data.status === 'started'}
				<span><span class="text-fg">{e.author_name}</span> ran {e.data.script ?? 'an ad-hoc script'} on {e.data.hostname}. <a class="link" href="/jobs/{e.data.job_id}">View job</a></span>
			{:else}
				<span>
				<details>
					<summary class="cursor-pointer">
						{e.data.script ?? 'Ad-hoc script'} on {e.data.hostname} finished <JobBadge status={e.data.status as never} />
						{#if e.data.exit_code !== null && e.data.exit_code !== undefined}<span class="text-xs">exit {e.data.exit_code}</span>{/if}
					</summary>
					{#if e.body}<pre class="code-block mt-2 max-h-72 text-xs">{e.body}</pre>{:else}<p class="mt-1 text-xs">No output.</p>{/if}
				</details>
				<a class="link inline-flex h-6 items-center" href="/jobs/{e.data.job_id}">View job</a>
				</span>
			{/if}
		{:else if e.kind === 'session'}
			{#if e.data.kind === 'desktop'}<MonitorUp class="size-3.5 shrink-0" aria-hidden="true" />{:else}<SquareTerminal class="size-3.5 shrink-0" aria-hidden="true" />{/if}
			<span><span class="text-fg">{e.author_name}</span>: {e.body}</span>
		{:else if e.kind === 'merge'}
			<GitMerge class="size-3.5 shrink-0" aria-hidden="true" />
			{#if e.data.into}
				<span><span class="text-fg">{e.author_name}</span> merged this into <a class="link" href="/tickets/{e.data.into}">{ticketNumber(e.data.into_number as number)}</a></span>
			{:else}
				<span><span class="text-fg">{e.author_name}</span> merged in <a class="link" href="/tickets/{e.data.from}">{ticketNumber(e.data.from_number as number)}</a> ({e.data.subject})</span>
			{/if}
		{:else if e.kind === 'agent'}
			<Link2 class="size-3.5 shrink-0" aria-hidden="true" />
			<span><span class="text-fg">{e.author_name}</span> {e.data.linked ? 'linked' : 'unlinked'} {e.data.hostname ?? 'an agent'}</span>
		{:else if e.kind === 'doc'}
			<FileText class="size-3.5 shrink-0" aria-hidden="true" />
			<span><span class="text-fg">{e.author_name}</span> {e.data.linked ? 'linked' : 'unlinked'} {e.data.title ?? 'a page'}</span>
		{:else if e.kind === 'sla'}
			<Timer class={cx('size-3.5 shrink-0', e.data.event === 'sla_breach' ? 'text-danger' : 'text-warning')} aria-hidden="true" />
			<span class={e.data.event === 'sla_breach' ? 'text-danger' : ''}>{e.body}</span>
		{:else if e.kind === 'split'}
			<Scissors class="size-3.5 shrink-0" aria-hidden="true" />
			{#if e.data.to}
				<span><span class="text-fg">{e.author_name}</span> split an entry off into <a class="link" href="/tickets/{e.data.to}">{ticketNumber(e.data.to_number as number)}</a></span>
			{:else}
				<span><span class="text-fg">{e.author_name}</span> split this off <a class="link" href="/tickets/{e.data.from}">{ticketNumber(e.data.from_number as number)}</a></span>
			{/if}
		{:else if e.kind === 'time'}
			<Clock class="size-3.5 shrink-0" aria-hidden="true" />
			<span><span class="text-fg">{e.author_name}</span> logged {Math.floor(Number(e.data.minutes) / 60) ? `${Math.floor(Number(e.data.minutes) / 60)} h ` : ''}{Number(e.data.minutes) % 60 ? `${Number(e.data.minutes) % 60} min` : ''} of {e.data.work_type}{e.data.billable ? '' : ' (not billable)'}{#if e.body}: <span class="break-words whitespace-pre-wrap">{e.body}</span>{/if}</span>
		{:else if e.kind === 'link'}
			{#if e.data.kb_article_id}<BookOpen class="size-3.5 shrink-0" aria-hidden="true" />{:else}<Link2 class="size-3.5 shrink-0" aria-hidden="true" />{/if}
			<span>
				<span class="text-fg">{e.author_name}</span>: {e.body}
				{#if e.data.kb_article_id}<a class="link ml-1" href="/kb/{e.data.kb_article_id}">Open the article</a>{:else if e.data.other_id && e.data.linked !== false}<a class="link ml-1" href="/tickets/{e.data.other_id}">Open {ticketNumber(Number(e.data.other_number))}</a>{/if}
			</span>
		{:else if e.kind === 'rule'}
			<Workflow class="size-3.5 shrink-0" aria-hidden="true" />
			<span><span class="text-fg">{e.author_name}</span>: {e.body}</span>
		{:else if e.kind === 'approval'}
			<ShieldCheck class="size-3.5 shrink-0" aria-hidden="true" />
			<span><span class="text-fg">{e.author_name}</span>: <span class="break-words whitespace-pre-wrap">{e.body}</span></span>
		{:else if e.kind === 'call'}
			<Phone class="size-3.5 shrink-0" aria-hidden="true" />
			<span><span class="text-fg">{e.author_name}</span>: <span class="break-words whitespace-pre-wrap">{e.body || 'Logged a call.'}</span></span>
		{:else if e.kind === 'reminder'}
			<AlarmClock class="size-3.5 shrink-0" aria-hidden="true" />
			<span>{e.body || 'Reminder.'}</span>
		{:else if e.kind === 'csat'}
			{#if e.data.rating === 'good'}<Smile class="text-success size-3.5 shrink-0" aria-hidden="true" />{:else}<Frown class="text-danger size-3.5 shrink-0" aria-hidden="true" />{/if}
			<span><span class="text-fg">{e.author_name}</span> rated the service <strong>{e.data.rating === 'good' ? 'good' : 'bad'}</strong>{#if e.body.includes('\n\n')}: “{e.body.split('\n\n').slice(1).join('\n\n')}”{/if}</span>
		{/if}
		<time class="shrink-0 pt-px text-xs" datetime={e.created_at} title={datetime(e.created_at)}>{ago(e.created_at)}</time>
	</div>
{/if}
