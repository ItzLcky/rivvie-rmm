<script lang="ts">
	import { page } from '$app/state';
	import { ArrowLeft, CircleCheck, Download, GitMerge, Lock, Paperclip, Pencil, Plus, RotateCcw, Send, ShieldCheck, ThumbsDown, ThumbsUp } from '@lucide/svelte';
	import { ago, bytes, cx, datetime } from '#lib/format.js';
	import { attachmentUrl, portal, PortalError } from '#lib/portal/api.js';
	import { formWith, isDone, ticketNumber } from '#lib/portal/format.js';
	import FilePicker from '#lib/portal/FilePicker.svelte';
	import AnswerInput from '#lib/portal/AnswerInput.svelte';
	import Body from '#lib/portal/Body.svelte';
	import Progress from '#lib/portal/Progress.svelte';
	import StatusBadge from '#lib/portal/StatusBadge.svelte';
	import { loadMe } from '#lib/portal/me.svelte.js';
	import type { PortalAttachment, PortalEvent, PortalField, PortalTicketDetail } from '#lib/portal/types.js';
	import AddressChips from '#lib/components/ticket/AddressChips.svelte';
	import Modal from '#lib/ui/Modal.svelte';
	import { toast } from '#lib/toast.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import ErrorState from '#lib/ui/ErrorState.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	const id = $derived(page.params.id ?? '');

	let t = $state<PortalTicketDetail | null>(null);
	let error = $state<string>('');
	let missing = $state(false);
	let seq = 0;

	async function load(quiet = false) {
		const n = ++seq;
		if (!quiet) {
			t = null;
			error = '';
			missing = false;
		}
		try {
			const d = await portal.get<PortalTicketDetail>(`/tickets/${id}`);
			if (n === seq) t = d;
		} catch (e) {
			if (n !== seq) return;
			if (e instanceof PortalError && (e.status === 404 || e.status === 400)) missing = true;
			else if (!quiet) error = e instanceof Error ? e.message : String(e);
		}
	}

	$effect(() => {
		void id;
		load();
	});

	const eventIds = $derived(new Set(t?.events.map((e) => e.id) ?? []));
	const filesOf = (e: PortalEvent) => t?.attachments.filter((a) => a.event_id === e.id) ?? [];
	// Files whose entry isn't shown (shouldn't normally happen, but never hide a file).
	const loose = $derived(t?.attachments.filter((a) => a.event_id === null || !eventIds.has(a.event_id)) ?? []);

	const closed = $derived(!!t && (t.status_category === 'closed' || !!t.merged_into));
	const canResolve = $derived(!!t && !t.merged_into && !isDone(t.status_category));

	let body = $state('');
	let files = $state<File[]>([]);
	let sending = $state(false);
	let replyError = $state('');

	async function send(e: SubmitEvent) {
		e.preventDefault();
		if (!body.trim() && !files.length) {
			replyError = 'Write a message or attach a file first.';
			return;
		}
		sending = true;
		replyError = '';
		try {
			await portal.form(`/tickets/${id}/messages`, formWith({ body }, files));
			body = '';
			files = [];
			toast.success('Message sent');
			await load(true);
		} catch (e) {
			const m = e instanceof Error ? e.message : String(e);
			replyError = m.charAt(0).toUpperCase() + m.slice(1);
		} finally {
			sending = false;
		}
	}

	function keydown(e: KeyboardEvent) {
		if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
			e.preventDefault();
			(e.currentTarget as HTMLTextAreaElement).form?.requestSubmit();
		}
	}

	let resolving = $state(false);
	async function resolve() {
		resolving = true;
		try {
			await portal.post(`/tickets/${id}/resolve`);
			toast.success('Marked as resolved. Thanks for letting us know.');
			await load(true);
		} catch (e) {
			toast.error(e);
		} finally {
			resolving = false;
		}
	}

	// --- T5: approvals, rating, reopening, CC and fields -----------------------------------------
	const waitingOnMe = $derived(t?.approvals?.find((a) => a.waiting) ?? null);
	let approvalComment = $state('');
	let deciding = $state<'approve' | 'reject' | null>(null);
	async function decide(decision: 'approve' | 'reject') {
		if (!waitingOnMe) return;
		deciding = decision;
		try {
			await portal.post(`/approvals/${waitingOnMe.id}`, { decision, comment: approvalComment });
			toast.success(decision === 'approve' ? 'Approved. Thank you.' : 'Rejected. The support team has been told.');
			approvalComment = '';
			await Promise.all([load(true), loadMe(true)]);
		} catch (e) {
			toast.error(e);
		} finally {
			deciding = null;
		}
	}

	let rating = $state<'good' | 'bad' | null>(null);
	let ratingComment = $state('');
	let rated = $state(false);
	let rating_busy = $state(false);
	$effect(() => {
		rating = t?.csat?.rating ?? null;
		ratingComment = t?.csat?.comment ?? '';
		rated = !!t?.csat?.rating;
	});
	async function rate() {
		if (!rating) return;
		rating_busy = true;
		try {
			await portal.post(`/tickets/${id}/csat`, { rating, comment: ratingComment });
			rated = true;
			toast.success('Thanks for your feedback');
			await load(true);
		} catch (e) {
			toast.error(e);
		} finally {
			rating_busy = false;
		}
	}

	let reopening = $state(false);
	let reopenReason = $state('');
	let reopenBusy = $state(false);
	async function reopen(e: SubmitEvent) {
		e.preventDefault();
		reopenBusy = true;
		try {
			await portal.post(`/tickets/${id}/reopen`, { reason: reopenReason });
			toast.success('Reopened. We’ll take another look.');
			reopening = false;
			reopenReason = '';
			await load(true);
		} catch (e) {
			toast.error(e);
		} finally {
			reopenBusy = false;
		}
	}

	let ccEditing = $state(false);
	let ccDraft = $state<string[]>([]);
	let ccBusy = $state(false);
	function editCc() {
		ccDraft = [...(t?.cc ?? [])];
		ccEditing = true;
	}
	async function saveCc() {
		ccBusy = true;
		try {
			await portal.put(`/tickets/${id}/cc`, { cc: ccDraft });
			ccEditing = false;
			toast.success('Saved');
			await load(true);
		} catch (e) {
			toast.error(e);
		} finally {
			ccBusy = false;
		}
	}

	const shownFields = $derived(t?.fields ?? []);
	const editable = $derived(shownFields.some((f) => f.editable));
	let fieldsEditing = $state(false);
	let fieldDraft = $state<Record<string, string>>({});
	let fieldsBusy = $state(false);
	const asText = (v: PortalField['value']) => (v === null || v === undefined ? '' : String(v));
	function showValue(f: PortalField): string {
		if (f.value === null || f.value === undefined || f.value === '') return '–';
		if (f.kind === 'bool') return f.value ? 'Yes' : 'No';
		if (f.kind === 'date' && typeof f.value === 'string') return new Date(`${f.value}T00:00:00`).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' });
		return String(f.value);
	}
	function editFields() {
		fieldDraft = Object.fromEntries(shownFields.filter((f) => f.editable).map((f) => [f.name, asText(f.value)]));
		fieldsEditing = true;
	}
	async function saveFields(e: SubmitEvent) {
		e.preventDefault();
		const values: Record<string, string | boolean | null> = {};
		for (const f of shownFields.filter((x) => x.editable)) {
			const v = fieldDraft[f.name] ?? '';
			values[f.name] = f.kind === 'bool' ? v === 'true' : v.trim() === '' ? null : v;
		}
		fieldsBusy = true;
		try {
			await portal.put(`/tickets/${id}/fields`, { values });
			fieldsEditing = false;
			toast.success('Saved');
			await load(true);
		} catch (e) {
			toast.error(e);
		} finally {
			fieldsBusy = false;
		}
	}

	const verb = (e: PortalEvent) => (e.kind === 'created' ? 'opened the request' : e.author_kind === 'staff' ? 'replied' : 'wrote');
</script>

<svelte:head>
	{#if t}<title>{ticketNumber(t.number)} {t.subject} · Support portal</title>{/if}
</svelte:head>

{#snippet fileList(list: PortalAttachment[])}
	<ul class="flex flex-wrap gap-2" aria-label="Attachments">
		{#each list as a (a.id)}
			<li class="max-w-full">
				<a
					href={attachmentUrl(id, a.id)}
					download={a.name}
					class="border-border bg-raised hover:bg-hover focus-visible:ring-accent/40 inline-flex h-8 max-w-full items-center gap-1.5 rounded-md border px-2 text-xs focus-visible:ring-2 focus-visible:outline-none"
				>
					<Paperclip class="size-3.5 shrink-0" aria-hidden="true" />
					<span class="truncate">{a.name}</span>
					<span class="text-muted shrink-0">{bytes(a.size)}</span>
					<Download class="text-muted size-3.5 shrink-0" aria-hidden="true" />
					<span class="sr-only">(download)</span>
				</a>
			</li>
		{/each}
	</ul>
{/snippet}

<div class="space-y-6">
	<a href="/portal" class="text-muted hover:text-fg inline-flex items-center gap-1 text-sm"><ArrowLeft class="size-4" aria-hidden="true" />All requests</a>

	{#if missing}
		<div class="card">
			<EmptyState title="Request not found" description="It may have been removed, or it belongs to someone else in your organisation.">
				{#snippet action()}<Button href="/portal">Back to your requests</Button>{/snippet}
			</EmptyState>
		</div>
	{:else if error}
		<div class="card"><ErrorState {error} onretry={() => load()} /></div>
	{:else if !t}
		<div class="card space-y-3 p-4"><Skeleton lines={8} /></div>
	{:else}
		<div class="flex flex-wrap items-start justify-between gap-4">
			<div class="min-w-0">
				<p class="text-muted font-mono text-xs">{ticketNumber(t.number)}</p>
				<h1 class="mt-1 text-2xl font-medium break-words">{t.subject}</h1>
				<div class="text-muted mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
					<StatusBadge category={t.status_category} label={t.portal_label} />
					<span>Opened <time datetime={t.created_at} title={datetime(t.created_at)}>{ago(t.created_at)}</time>{t.contact_name ? ` by ${t.contact_name}` : ''}</span>
				</div>
			</div>
			<div class="flex flex-wrap gap-2">
				{#if t.can_reopen}<Button icon={RotateCcw} onclick={() => (reopening = true)}>Reopen</Button>{/if}
				{#if canResolve}
					<Button icon={CircleCheck} loading={resolving} onclick={resolve}>Mark as resolved</Button>
				{/if}
			</div>
		</div>

		{#if !t.merged_into}
			<div class="card px-3 py-4 sm:px-6"><Progress category={t.status_category} /></div>
		{/if}

		{#if waitingOnMe}
			<section class="card border-accent/40 space-y-3 p-4" aria-labelledby="approve-h">
				<div class="flex items-start gap-3">
					<ShieldCheck class="text-accent mt-0.5 size-5 shrink-0" aria-hidden="true" />
					<div class="min-w-0">
						<h2 id="approve-h" class="text-[0.9375rem] font-semibold tracking-tight">Your approval is needed</h2>
						<p class="text-muted mt-0.5 text-sm">The support team is waiting for your decision before they go ahead.</p>
					</div>
				</div>
				<label for="approve-comment" class="label">Comment <span class="text-muted font-normal">(optional)</span></label>
				<Textarea id="approve-comment" rows={2} maxlength={5000} bind:value={approvalComment} disabled={!!deciding} />
				<div class="flex flex-wrap justify-end gap-2">
					<Button icon={ThumbsDown} loading={deciding === 'reject'} disabled={!!deciding} onclick={() => decide('reject')}>Reject</Button>
					<Button icon={ThumbsUp} variant="primary" loading={deciding === 'approve'} disabled={!!deciding} onclick={() => decide('approve')}>Approve</Button>
				</div>
			</section>
		{:else if t.approval_state === 'pending'}
			<p class="border-border bg-sunken flex items-center gap-2 rounded-md border px-3 py-2 text-sm"><ShieldCheck class="text-muted size-4 shrink-0" aria-hidden="true" />Waiting for approval before work starts.</p>
		{/if}

		{#if t.merged_into}
			<p class="border-border bg-sunken flex items-start gap-2 rounded-md border px-3 py-2 text-sm">
				<GitMerge class="text-muted mt-0.5 size-4 shrink-0" aria-hidden="true" />
				<span>
					This request was combined with
					<a class="link" href="/portal/tickets/{t.merged_into}">{t.merged_into_number ? ticketNumber(t.merged_into_number) : 'another request'}</a>; the conversation continues there.
				</span>
			</p>
		{:else if t.status_category === 'waiting_client'}
			<p class="border-warning/40 bg-warning-soft text-warning rounded-md border px-3 py-2 text-sm font-medium">We're waiting for your reply on this request.</p>
		{/if}

		<div class="grid grid-cols-[minmax(0,1fr)] items-start gap-6 lg:grid-cols-[minmax(0,1fr)_17rem]">
		<div class="min-w-0 space-y-6">
		<section aria-labelledby="conv-h">
			<h2 id="conv-h" class="sr-only">Conversation</h2>
			<ol class="space-y-4">
				{#each t.events as e (e.id)}
					{@const mine = e.author_kind === 'contact'}
					{@const list = filesOf(e)}
					<li class={cx('flex', mine ? 'justify-end sm:pl-12' : 'justify-start sm:pr-12')}>
						<article
							class={cx(
								'w-full overflow-hidden rounded-panel border shadow-card',
								mine ? 'border-accent/25 bg-accent-soft' : 'border-border bg-raised'
							)}
							aria-label="{mine ? 'Message' : 'Reply from support'} from {e.author_name}, {datetime(e.created_at)}"
						>
							<header class="flex flex-wrap items-center gap-x-2 gap-y-1 px-4 pt-3 text-sm">
								<span
									class={cx(
										'inline-flex size-6 shrink-0 items-center justify-center rounded-full text-[0.6875rem] font-semibold',
										mine ? 'bg-accent text-on-accent' : 'bg-nav text-white'
									)}
									aria-hidden="true">{(e.author_name || '?').charAt(0).toUpperCase()}</span
								>
								<span class="font-medium">{e.author_name}</span>
								<span class="text-muted text-xs">{mine ? verb(e) : `${verb(e)} · Support team`}</span>
								<time class="text-muted ml-auto text-xs" datetime={e.created_at} title={datetime(e.created_at)}>{ago(e.created_at)}</time>
							</header>
							{#if e.body}
								<Body body={e.body} format={e.format} ticketId={id} class="px-4 py-2 text-sm" />
							{:else if e.kind === 'created' && !list.length}
								<p class="text-muted px-4 py-2 text-sm">No description.</p>
							{:else}
								<div class="h-2"></div>
							{/if}
							{#if list.length}<div class="px-4 pb-3">{@render fileList(list)}</div>{/if}
						</article>
					</li>
				{/each}
			</ol>
			{#if loose.length}
				<div class="card mt-4 p-4">
					<h3 class="mb-2 text-sm font-medium">Other files</h3>
					{@render fileList(loose)}
				</div>
			{/if}
		</section>

		{#if closed}
			<div class="card flex flex-col items-start gap-3 p-4 sm:flex-row sm:items-center">
				<Lock class="text-muted size-5 shrink-0" aria-hidden="true" />
				<p class="flex-1 text-sm">
					{#if t.merged_into}This request was combined with another one, so it can't take new messages.{:else}This request is closed, so it can't take new messages. If you still need help, open a new request.{/if}
				</p>
				<Button variant="primary" href="/portal/tickets/new" icon={Plus}>New request</Button>
			</div>
		{:else}
			<form class="card space-y-3 p-4" onsubmit={send} aria-labelledby="reply-h">
				<h2 id="reply-h" class="text-[0.9375rem] font-semibold tracking-tight">Reply</h2>
				{#if t.status_category === 'resolved'}
					<p class="text-muted text-sm">This request is resolved. Sending a message reopens it{#if t.reopen_until} (until {new Date(t.reopen_until).toLocaleDateString(undefined, { day: 'numeric', month: 'short' })}, when it closes){/if}.</p>
				{/if}
				<label for="reply-body" class="sr-only">Your message</label>
				<Textarea id="reply-body" rows={5} bind:value={body} onkeydown={keydown} placeholder="Write a message to the support team…" disabled={sending} />
				<div class="flex flex-wrap items-start gap-3">
					<FilePicker id="reply-files" bind:files disabled={sending} />
					<Button variant="primary" type="submit" class="ml-auto" icon={Send} loading={sending} title="Ctrl+Enter">Send</Button>
				</div>
				{#if replyError}<p class="bg-danger-soft text-danger rounded-md px-3 py-2 text-sm" role="alert">{replyError}</p>{/if}
			</form>
		{/if}

		{#if t.can_rate}
			<section class="card space-y-3 p-4" aria-labelledby="rate-h">
				<h2 id="rate-h" class="text-[0.9375rem] font-semibold tracking-tight">{rated ? 'Your feedback' : 'How did we do?'}</h2>
				<div class="flex flex-wrap gap-2" role="radiogroup" aria-label="Rating">
					{#each [{ v: 'good', l: 'Good', icon: ThumbsUp }, { v: 'bad', l: 'Not good', icon: ThumbsDown }] as const as o (o.v)}
						<button
							type="button"
							role="radio"
							aria-checked={rating === o.v}
							class={cx(
								'inline-flex h-9 items-center gap-2 rounded-md border px-3 text-sm font-medium transition-colors focus-visible:ring-2 focus-visible:ring-accent/40 focus-visible:outline-none',
								rating === o.v ? (o.v === 'good' ? 'border-success bg-success-soft text-success' : 'border-danger bg-danger-soft text-danger') : 'border-border hover:bg-hover'
							)}
							onclick={() => ((rating = o.v), (rated = false))}><o.icon class="size-4" aria-hidden="true" />{o.l}</button
						>
					{/each}
				</div>
				{#if rating && !rated}
					<label for="rate-comment" class="label">Anything you'd like to add? <span class="text-muted font-normal">(optional)</span></label>
					<Textarea id="rate-comment" rows={2} maxlength={5000} bind:value={ratingComment} disabled={rating_busy} />
					<div class="flex justify-end"><Button variant="primary" loading={rating_busy} onclick={rate}>Send feedback</Button></div>
				{:else if rated}
					<p class="text-muted text-sm">Thanks for telling us.{#if t.csat?.comment} You wrote: “{t.csat.comment}”{/if}</p>
				{/if}
			</section>
		{/if}
		</div>

		<aside class="min-w-0 space-y-4" aria-label="Request details">
			<section class="card p-4" aria-labelledby="cc-h">
				<div class="mb-2 flex items-center justify-between gap-2">
					<h2 id="cc-h" class="text-sm font-semibold">Copied on replies</h2>
					{#if t.can_edit_cc && !ccEditing}<Button size="xs" variant="ghost" icon={Pencil} onclick={editCc}>Edit</Button>{/if}
				</div>
				{#if ccEditing}
					<div class="border-border rounded-md border px-2 py-1.5"><AddressChips bind:values={ccDraft} label="Email addresses to copy" placeholder="name@example.com" /></div>
					<p class="hint">They get our replies too. Press Enter after each address.</p>
					<div class="mt-2 flex justify-end gap-2">
						<Button size="sm" variant="ghost" onclick={() => (ccEditing = false)} disabled={ccBusy}>Cancel</Button>
						<Button size="sm" variant="primary" loading={ccBusy} onclick={saveCc}>Save</Button>
					</div>
				{:else if t.cc?.length}
					<ul class="space-y-1 text-sm">{#each t.cc as a (a)}<li class="truncate" title={a}>{a}</li>{/each}</ul>
				{:else}
					<p class="text-muted text-sm">Nobody else. Add colleagues who should see our replies.</p>
				{/if}
			</section>

			{#if shownFields.length}
				<section class="card p-4" aria-labelledby="fields-h">
					<div class="mb-2 flex items-center justify-between gap-2">
						<h2 id="fields-h" class="text-sm font-semibold">Details</h2>
						{#if editable && !fieldsEditing}<Button size="xs" variant="ghost" icon={Pencil} onclick={editFields}>Edit</Button>{/if}
					</div>
					{#if fieldsEditing}
						<form class="space-y-3" onsubmit={saveFields}>
							{#each shownFields as f (f.name)}
								{#if f.editable}
									<div>
										{#if f.kind !== 'bool'}<label class="label" for="pf-{f.name}">{f.label}</label>{/if}
										<AnswerInput id="pf-{f.name}" kind={f.kind} options={f.options} label={f.label} bind:value={fieldDraft[f.name]} disabled={fieldsBusy} />
										{#if f.description}<p class="hint">{f.description}</p>{/if}
									</div>
								{:else}
									<div><div class="text-muted text-xs">{f.label}</div><div class="text-sm">{showValue(f)}</div></div>
								{/if}
							{/each}
							<div class="flex justify-end gap-2">
								<Button size="sm" variant="ghost" onclick={() => (fieldsEditing = false)} disabled={fieldsBusy}>Cancel</Button>
								<Button size="sm" variant="primary" type="submit" loading={fieldsBusy}>Save</Button>
							</div>
						</form>
					{:else}
						<dl class="space-y-2">
							{#each shownFields as f (f.name)}
								<div><dt class="text-muted text-xs">{f.label}</dt><dd class="text-sm break-words">{showValue(f)}</dd></div>
							{/each}
						</dl>
					{/if}
				</section>
			{/if}
		</aside>
		</div>
	{/if}
</div>

{#if reopening && t}
	<Modal title="Reopen this request" description="Tell us what's still wrong, and we'll pick it up again." onclose={() => (reopening = false)}>
		<form id="reopen-form" onsubmit={reopen}>
			<label for="reopen-reason" class="label">What's still wrong?</label>
			<Textarea id="reopen-reason" rows={4} maxlength={5000} bind:value={reopenReason} disabled={reopenBusy} />
		</form>
		{#snippet footer()}
			<Button variant="ghost" onclick={() => (reopening = false)} disabled={reopenBusy}>Cancel</Button>
			<Button variant="primary" type="submit" form="reopen-form" icon={RotateCcw} loading={reopenBusy}>Reopen</Button>
		{/snippet}
	</Modal>
{/if}
