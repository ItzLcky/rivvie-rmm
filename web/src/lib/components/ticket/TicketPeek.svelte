<script lang="ts">
	import { ExternalLink, X } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { ago, cx, datetime } from '#lib/format.js';
	import { onLive } from '#lib/live.svelte.js';
	import { resource } from '#lib/resource.svelte.js';
	import { renderTicketMd } from '#lib/servicedesk/markdown.js';
	import { ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { can } from '#lib/session.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { TicketDetail, TicketEvent } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Segmented from '#lib/ui/Segmented.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import PriorityBadge from './PriorityBadge.svelte';
	import SlaBadge from './SlaBadge.svelte';
	import TicketStatus from './TicketStatus.svelte';
	import '#lib/docs/doc.css';
	import '#lib/servicedesk/ticket-md.css';

	/**
	 * A ticket beside the list: its properties, latest messages and a quick reply or note,
	 * without leaving the list. Opening it marks the ticket read.
	 */
	let { id, onclose, onchanged, replyFocus = 0 }: { id: string; onclose: () => void; onchanged?: () => void; /** Bump to focus the reply box. */ replyFocus?: number } = $props();

	const t = resource(() => api.get<TicketDetail>(`/tickets/${id}`), { keep: false });
	onLive((e) => {
		if (e.type === 'ticket' && (e as { id?: string }).id === id) t.reload();
	});

	const talk = (e: TicketEvent) => ['created', 'reply', 'message', 'note', 'resolution'].includes(e.kind) && e.body;
	const recent = $derived((t.data?.events ?? []).filter(talk).slice(-5).reverse());

	let kind = $state<'reply' | 'note'>('reply');
	let body = $state('');
	let sending = $state(false);
	let box = $state<HTMLTextAreaElement | null>(null);
	$effect(() => {
		if (replyFocus) setTimeout(() => box?.focus(), 0);
	});
	$effect(() => {
		void id;
		body = '';
	});

	async function send(e: SubmitEvent) {
		e.preventDefault();
		if (!body.trim()) return;
		sending = true;
		const ok = await attempt(() => api.post(`/tickets/${id}/events`, { kind, body: body.trim() }), kind === 'reply' ? 'Reply sent.' : 'Note added.');
		sending = false;
		if (ok) {
			body = '';
			t.reload();
			onchanged?.();
		}
	}
	function onkey(e: KeyboardEvent) {
		if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') (e.currentTarget as HTMLFormElement).requestSubmit();
	}
</script>

<section class="card flex h-full min-h-0 flex-col overflow-hidden" aria-label="Ticket preview">
	<header class="border-border flex items-start gap-2 border-b px-4 py-3">
		<div class="min-w-0 flex-1">
			{#if t.data}
				<div class="text-muted font-mono text-xs">{ticketNumber(t.data.number)}</div>
				<h2 class="font-semibold">{t.data.subject}</h2>
			{:else}
				<Skeleton class="h-4 w-2/3" />
			{/if}
		</div>
		<IconButton icon={ExternalLink} label="Open the ticket" href="/tickets/{id}" size="sm" />
		<IconButton icon={X} label="Close the preview" size="sm" onclick={onclose} />
	</header>
	<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
	<div class="min-h-0 flex-1 overflow-y-auto" tabindex="0" role="region" aria-label="Details and latest messages">
		{#if t.data}
			{@const d = t.data}
			<dl class="border-border grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5 border-b px-4 py-3 text-sm">
				<dt class="text-muted">Status</dt><dd><TicketStatus name={d.status_name} category={d.status_category} /></dd>
				<dt class="text-muted">Priority</dt><dd><PriorityBadge priority={d.priority} /></dd>
				<dt class="text-muted">Owner</dt><dd>{d.assignee_name ?? 'Unassigned'}{#if d.resources.length}<span class="text-muted">{` + ${d.resources.map((r) => r.name).join(', ')}`}</span>{/if}</dd>
				<dt class="text-muted">Client</dt><dd>{d.client_name ?? 'Triage'}</dd>
				<dt class="text-muted">Contact</dt><dd class="truncate">{d.contact_name ?? (d.requester_name || d.requester_email || '–')}</dd>
				<dt class="text-muted">Board</dt><dd>{d.board_name}{#if d.category_name}<span class="text-muted">{` · ${d.category_name}`}</span>{/if}</dd>
				{#if d.sla_policy_id}<dt class="text-muted">SLA</dt><dd><SlaBadge ticket={d} /></dd>{/if}
				{#if d.due_at}<dt class="text-muted">Due</dt><dd title={datetime(d.due_at)}>{ago(d.due_at)}</dd>{/if}
			</dl>
			<ol class="divide-border divide-y" aria-label="Latest messages">
				{#each recent as e (e.id)}
					<li class={cx('px-4 py-3', e.kind === 'note' && 'bg-warning-soft/40')}>
						<div class="text-muted mb-1 flex items-center justify-between gap-2 text-xs">
							<span class="text-fg truncate font-medium">{e.author_name}</span>
							<span class="shrink-0">{e.kind === 'note' ? 'Note · ' : e.kind === 'resolution' ? 'Resolution · ' : ''}<span title={datetime(e.created_at)}>{ago(e.created_at)}</span></span>
						</div>
						{#if e.data?.format === 'md'}
							<div class="doc-prose ticket-md line-clamp-6 text-sm break-words">{@html renderTicketMd(e.body, { ticketId: id })}</div>
						{:else}
							<p class="line-clamp-6 text-sm whitespace-pre-wrap">{e.body}</p>
						{/if}
					</li>
				{:else}
					<li class="text-muted px-4 py-6 text-center text-sm">No messages yet.</li>
				{/each}
			</ol>
		{:else if t.error}
			<p class="text-danger p-4 text-sm">{t.error.message}</p>
		{:else}
			<div class="space-y-2 p-4"><Skeleton class="h-3.5 w-1/2" /><Skeleton class="h-3.5 w-2/3" /><Skeleton class="h-3.5 w-1/3" /></div>
		{/if}
	</div>
	{#if can('technician') && t.data && !t.data.merged_into}
		<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
		<form class="border-border space-y-2 border-t p-3" onsubmit={send} onkeydown={onkey} aria-label="Quick reply">
			<Segmented label="Reply or note" value={kind} onchange={(v) => (kind = v)} options={[{ value: 'reply', label: 'Reply' }, { value: 'note', label: 'Internal note' }]} />
			<textarea bind:value={body} bind:this={box} rows="3" class="control w-full" aria-label={kind === 'reply' ? 'Reply to the client' : 'Internal note'} placeholder={kind === 'reply' ? (t.data.reply_to ? `Emailed to ${t.data.reply_to}` : 'Shown in the portal') : 'Only the team sees this'}></textarea>
			<div class="flex items-center justify-end gap-2">
				<span class="text-muted mr-auto text-xs">Ctrl+Enter sends</span>
				<Button size="sm" variant="primary" type="submit" loading={sending} disabled={!body.trim()}>{kind === 'reply' ? 'Send reply' : 'Add note'}</Button>
			</div>
		</form>
	{/if}
</section>
