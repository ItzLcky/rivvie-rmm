<script lang="ts">
	import { AlarmClock, ArrowRightLeft, BellRing, CircleCheck, Clock, FileText, Frown, GitMerge, Link2, Mail, MonitorUp, Paperclip, Play, Scissors, Smile, SquareTerminal, StickyNote, Timer } from '@lucide/svelte';
	import { ago, bytes, cx, datetime } from '#lib/format.js';
	import { hm } from '#lib/servicedesk/core.svelte.js';
	import { attachmentHref as href, isImage, priorityOf, sourceLabels, ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import type { TicketDetail, TicketEvent } from '#lib/types.js';
	import Badge from '#lib/ui/Badge.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import JobBadge from '#lib/components/JobBadge.svelte';

	/** One timeline entry: a message card (request, reply, note) or a one-line system event. */
	let { e, t, tech, onsplit }: { e: TicketEvent; t: TicketDetail; tech: boolean; onsplit: (e: TicketEvent) => void } = $props();

	const fieldLabels: Record<string, string> = {
		status: 'status', subject: 'subject', priority: 'priority', assignee: 'assignee', client: 'client', site: 'site',
		contact: 'contact', board: 'board', type: 'type', team: 'team', category: 'category', parent: 'parent ticket', due: 'due date',
		follow_up: 'follow-up', estimate: 'estimate', contract: 'contract', billing: 'billing', cc: 'CC', resources: 'resources'
	};
	const billingLabels: Record<string, string> = { default: 'as the work type says', billable: 'billable', no_charge: 'no charge' };
	function changeText(e: TicketEvent): string {
		const d = e.data as { field: string; from: unknown; to: unknown };
		const show = (v: unknown): string => {
			if (v === null || v === undefined || v === '' || (Array.isArray(v) && !v.length)) return 'none';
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
		return `changed the ${fieldLabels[d.field] ?? d.field} from ${show(d.from)} to ${show(d.to)}`;
	}
	const conversational = (k: string) => k === 'created' || k === 'reply' || k === 'message' || k === 'note' || k === 'resolution';
	const files = $derived(t.attachments.filter((a) => a.event_id === e.id));
</script>

{#if conversational(e.kind)}
	<article
		class={cx(
			'card overflow-hidden',
			e.kind === 'note' && 'border-warning/40 bg-warning-soft/40',
			e.kind === 'reply' && 'border-accent/30',
			e.kind === 'resolution' && 'border-success/40'
		)}
		aria-label="{e.kind === 'note' ? 'Internal note' : e.kind === 'reply' ? 'Reply' : e.kind === 'resolution' ? 'Resolution' : 'Message'} from {e.author_name}"
	>
		<header class="flex flex-wrap items-center gap-x-2 gap-y-1 px-4 pt-3 text-sm">
			<span class="font-medium">{e.author_name}</span>
			<span class="text-muted text-xs">
				{#if e.kind === 'created'}opened the ticket{t.source !== 'dashboard' ? ` via ${sourceLabels[t.source]?.toLowerCase()}` : ''}{:else if e.kind === 'message'}wrote{#if e.data.from}{' by email'}{/if}{:else if e.kind === 'reply'}replied{#if e.data.from_parent}{` on ${ticketNumber(e.data.parent_number as number)}`}{/if}{:else if e.kind === 'resolution'}wrote the resolution{:else}added an internal note{/if}
			</span>
			{#if e.kind === 'note'}<Badge tone="warning" icon={StickyNote}>Internal</Badge>{/if}
			{#if e.kind === 'resolution'}<Badge tone="success" icon={CircleCheck}>Resolution</Badge>{#if !e.public}<Badge tone="warning">Internal</Badge>{/if}{/if}
			<time class="text-muted ml-auto text-xs" datetime={e.created_at} title={datetime(e.created_at)}>{ago(e.created_at)}</time>
			{#if tech && !t.merged_into && e.kind !== 'created'}
				<IconButton size="sm" icon={Scissors} label="Split into a new ticket" onclick={() => onsplit(e)} class="-my-1 -mr-2" />
			{/if}
		</header>
		{#if e.body}<div class="px-4 py-2 text-sm break-words whitespace-pre-wrap">{e.body}</div>{:else if e.kind === 'created'}<p class="text-muted px-4 py-2 text-sm">No description.</p>{/if}
		{#if files.length}
			<ul class="flex flex-wrap gap-2 px-4 pb-3">
				{#each files as a (a.id)}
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
		{#if e.kind === 'reply'}
			<footer class="text-muted border-border flex flex-wrap items-center gap-2 border-t px-4 py-1.5 text-xs">
				<Mail class="size-3.5" aria-hidden="true" />
				{#if e.email_status}
					Emailed to {e.email_to?.join(', ')}:
					<Badge tone={e.email_status === 'sent' ? 'success' : e.email_status === 'failed' ? 'danger' : 'neutral'}>{e.email_status === 'sent' ? 'Sent' : e.email_status === 'failed' ? 'Not sent' : 'Sending'}</Badge>
					{#if e.email_error && e.email_status !== 'sent'}<span class="text-danger">{e.email_error}</span>{/if}
				{:else}
					Not emailed: the ticket has no contact address.
				{/if}
			</footer>
		{/if}
	</article>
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
