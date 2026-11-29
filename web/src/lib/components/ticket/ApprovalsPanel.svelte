<script lang="ts">
	import { Check, Plus, ShieldCheck, Trash2, X } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { ago, datetime } from '#lib/format.js';
	import { ticketMeta } from '#lib/servicedesk/tickets.svelte.js';
	import { allowed, can, session } from '#lib/session.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { ApprovalState, TicketApproval, TicketApprovals, Technician } from '#lib/types.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Field from '#lib/ui/Field.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Modal from '#lib/ui/Modal.svelte';
	import Select from '#lib/ui/Select.svelte';

	/**
	 * The ticket's approval chain: who was asked, step by step, what they decided; ask for an
	 * approval, cancel it, or decide (the approver, or someone with desk.manage on their behalf).
	 * Self-contained: mount it with the ticket's id and client.
	 */
	let { ticketId, clientId, onchange }: { ticketId: string; clientId: string | null; onchange?: () => void } = $props();

	let data = $state<TicketApprovals | null>(null);
	let error = $state('');
	async function load() {
		try {
			data = await api.get<TicketApprovals>(`/tickets/${ticketId}/approvals`);
			error = '';
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		}
	}
	$effect(() => {
		void ticketId;
		load();
	});

	const tone: Record<ApprovalState, 'warning' | 'success' | 'danger' | 'neutral'> = { pending: 'warning', approved: 'success', rejected: 'danger', cancelled: 'neutral' };
	const label: Record<ApprovalState, string> = { pending: 'Waiting', approved: 'Approved', rejected: 'Rejected', cancelled: 'Cancelled' };
	const chainLabel = { none: 'Not asked', pending: 'Waiting for approval', approved: 'Approved', rejected: 'Rejected' };
	// The latest chain: rows requested at the latest time (one request inserts them together).
	const latest = $derived.by(() => {
		const rows = data?.approvals ?? [];
		if (!rows.length) return [] as TicketApproval[];
		const at = rows[0].requested_at;
		return rows.filter((r) => r.requested_at === at).sort((a, b) => a.step - b.step);
	});
	const older = $derived((data?.approvals ?? []).filter((r) => !latest.includes(r)));
	const mayDecide = (a: TicketApproval) => a.state === 'pending' && !!a.asked_at && (a.user_id === session.user?.id || allowed('desk.manage'));

	// --- asking ------------------------------------------------------------------------------
	type Row = { kind: 'user' | 'contact' | 'primary_contact'; id: string; step: number };
	let asking = $state<Row[] | null>(null);
	let techs = $state<Technician[]>([]);
	let contacts = $state<{ id: string; name: string; email: string }[]>([]);
	let busy = $state(false);
	async function startAsk() {
		asking = [{ kind: clientId ? 'primary_contact' : 'user', id: '', step: 1 }];
		techs = (await ticketMeta()).technicians;
		contacts = clientId ? await api.get<{ id: string; name: string; email: string }[]>(`/contacts?client_id=${clientId}`).catch(() => []) : [];
	}
	async function ask(e: SubmitEvent) {
		e.preventDefault();
		const approvers = asking!.map((r) => ({ kind: r.kind, step: r.step, user_id: r.kind === 'user' ? r.id : null, contact_id: r.kind === 'contact' ? r.id : null }));
		busy = true;
		let r: TicketApprovals | undefined;
		await attempt(async () => void (r = await api.post<TicketApprovals>(`/tickets/${ticketId}/approvals`, { approvers })), 'Approval requested.');
		busy = false;
		if (r) {
			data = r;
			asking = null;
			onchange?.();
		}
	}
	async function cancel() {
		const ok = await confirmAction({ title: 'Cancel the approval?', message: 'Nobody else is asked, and the links in the emails stop working.', confirmLabel: 'Cancel approval', danger: true });
		if (!ok) return;
		let r: TicketApprovals | undefined;
		await attempt(async () => void (r = await api.del<TicketApprovals>(`/tickets/${ticketId}/approvals`)), 'Approval cancelled.');
		if (r) {
			data = r;
			onchange?.();
		}
	}

	// --- deciding ----------------------------------------------------------------------------
	let deciding = $state<{ a: TicketApproval; approve: boolean; comment: string } | null>(null);
	async function decide(e: SubmitEvent) {
		e.preventDefault();
		const dd = deciding!;
		busy = true;
		let r: TicketApprovals | undefined;
		await attempt(
			async () => void (r = await api.post<TicketApprovals>(`/tickets/${ticketId}/approvals/${dd.a.id}`, { decision: dd.approve ? 'approve' : 'reject', comment: dd.comment })),
			dd.approve ? 'Approved.' : 'Rejected.'
		);
		busy = false;
		if (r) {
			data = r;
			deciding = null;
			onchange?.();
		}
	}
</script>

<section class="card" aria-labelledby="approvals-{ticketId}">
	<header class="border-border flex items-center gap-2 border-b px-4 py-2.5">
		<h2 id="approvals-{ticketId}" class="text-sm font-semibold">Approval</h2>
		{#if data}<Badge tone={data.state === 'pending' ? 'warning' : data.state === 'approved' ? 'success' : data.state === 'rejected' ? 'danger' : 'neutral'}>{chainLabel[data.state]}</Badge>{/if}
		{#if can('technician')}
			<span class="ml-auto">
				{#if data?.state === 'pending'}
					<Button size="sm" variant="danger-ghost" icon={Trash2} onclick={cancel}>Cancel</Button>
				{:else}
					<Button size="sm" icon={Plus} onclick={startAsk}>{data?.state === 'none' ? 'Ask for approval' : 'Ask again'}</Button>
				{/if}
			</span>
		{/if}
	</header>
	<div class="px-4 py-3 text-sm">
		{#if error}
			<p class="text-danger text-xs" role="alert">{error}</p>
		{:else if !data}
			<p class="text-muted text-xs" role="status">Loading…</p>
		{:else if !latest.length}
			<p class="text-muted text-xs">{data.waiting ? 'This type of ticket needs approval before it can move on.' : 'No approval asked for.'}</p>
		{:else}
			<ol class="space-y-2">
				{#each latest as a (a.id)}
					<li class="flex flex-wrap items-start gap-2">
						<span class="text-muted w-14 shrink-0 text-xs">Step {a.step}</span>
						<div class="min-w-0 flex-1">
							<div class="flex flex-wrap items-center gap-2">
								<span class="font-medium">{a.approver_name}</span>
								<Badge tone={tone[a.state]}>{a.state === 'pending' && !a.asked_at ? 'Not asked yet' : label[a.state]}</Badge>
							</div>
							<div class="text-muted text-xs">
								{#if a.decided_at}{a.decided_by_name && a.decided_by_name !== a.approver_name ? `${a.decided_by_name} for them, ` : ''}<span title={datetime(a.decided_at)}>{ago(a.decided_at)}</span>
								{:else if a.asked_at}Asked <span title={datetime(a.asked_at)}>{ago(a.asked_at)}</span>{:else}After step {a.step - 1}{/if}
							</div>
							{#if a.comment}<p class="mt-1 text-xs whitespace-pre-wrap">{a.comment}</p>{/if}
						</div>
						{#if mayDecide(a)}
							<span class="flex gap-1">
								<IconButton icon={Check} size="sm" label="Approve for {a.approver_name}" onclick={() => (deciding = { a, approve: true, comment: '' })} />
								<IconButton icon={X} size="sm" variant="danger-ghost" label="Reject for {a.approver_name}" onclick={() => (deciding = { a, approve: false, comment: '' })} />
							</span>
						{/if}
					</li>
				{/each}
			</ol>
			{#if older.length}<p class="text-muted mt-2 text-xs">Earlier requests: {older.length}</p>{/if}
		{/if}
	</div>
</section>

{#if asking}
	<Modal title="Ask for approval" description="Approvers of a step are asked together; the next step is asked once they all approve." onclose={() => (asking = null)}>
		<form id="ask-form" class="space-y-3" onsubmit={ask}>
			{#each asking as r, i (i)}
				<div class="border-border grid gap-2 rounded-md border p-3 sm:grid-cols-[6rem_1fr_1fr_auto] sm:items-end">
					<Field label="Step" id="ask-step-{i}"><Input id="ask-step-{i}" type="number" min={1} max={10} bind:value={() => r.step, (v) => (r.step = Number(v))} /></Field>
					<Field label="Who" id="ask-kind-{i}">
						<Select
							id="ask-kind-{i}"
							bind:value={() => r.kind, (v) => { r.kind = v; r.id = ''; }}
							options={[...(clientId ? [{ value: 'primary_contact' as const, label: "The client's primary contact" }, { value: 'contact' as const, label: 'A contact' }] : []), { value: 'user' as const, label: 'A colleague' }]}
						/>
					</Field>
					{#if r.kind === 'user'}
						<Field label="Colleague" id="ask-user-{i}">
							<Select id="ask-user-{i}" bind:value={r.id} required options={[{ value: '', label: 'Choose…', disabled: true }, ...techs.map((t) => ({ value: t.id, label: t.name }))]} />
						</Field>
					{:else if r.kind === 'contact'}
						<Field label="Contact" id="ask-contact-{i}">
							<Select id="ask-contact-{i}" bind:value={r.id} required options={[{ value: '', label: 'Choose…', disabled: true }, ...contacts.filter((c) => c.email).map((c) => ({ value: c.id, label: c.name }))]} />
						</Field>
					{:else}
						<span></span>
					{/if}
					<IconButton icon={Trash2} size="sm" variant="danger-ghost" label="Remove approver" disabled={asking.length === 1} onclick={() => asking!.splice(i, 1)} />
				</div>
			{/each}
			<Button size="sm" icon={Plus} onclick={() => asking!.push({ kind: 'user', id: '', step: Math.min(10, (asking!.at(-1)?.step ?? 0) + 1) })}>Approver</Button>
			<p class="text-muted text-xs">Each approver gets an email with approve and reject links that work once, for 14 days.</p>
		</form>
		{#snippet footer()}
			<Button onclick={() => (asking = null)}>Cancel</Button>
			<Button variant="primary" type="submit" form="ask-form" icon={ShieldCheck} loading={busy}>Ask</Button>
		{/snippet}
	</Modal>
{/if}

{#if deciding}
	{@const dd = deciding}
	<Modal title={dd.approve ? `Approve for ${dd.a.approver_name}` : `Reject for ${dd.a.approver_name}`} onclose={() => (deciding = null)}>
		<form id="decide-form" onsubmit={decide}>
			<Field label="Comment" id="decide-comment" hint={dd.a.user_id === session.user?.id ? undefined : 'Recorded as your decision on their behalf.'}>
				<Input id="decide-comment" bind:value={dd.comment} maxlength={5000} />
			</Field>
		</form>
		{#snippet footer()}
			<Button onclick={() => (deciding = null)}>Cancel</Button>
			<Button variant={dd.approve ? 'primary' : 'danger'} type="submit" form="decide-form" loading={busy}>{dd.approve ? 'Approve' : 'Reject'}</Button>
		{/snippet}
	</Modal>
{/if}
