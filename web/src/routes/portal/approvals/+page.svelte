<script lang="ts">
	import { ShieldCheck, ThumbsDown, ThumbsUp } from '@lucide/svelte';
	import { ago, datetime } from '#lib/format.js';
	import { portal } from '#lib/portal/api.js';
	import Body from '#lib/portal/Body.svelte';
	import { ticketNumber } from '#lib/portal/format.js';
	import { loadMe } from '#lib/portal/me.svelte.js';
	import type { PortalApproval } from '#lib/portal/types.js';
	import { toast } from '#lib/toast.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import ErrorState from '#lib/ui/ErrorState.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	/** Approvals waiting on the signed-in contact: what's asked, and approve or reject with a comment. */
	let list = $state<PortalApproval[] | null>(null);
	let error = $state('');
	async function load() {
		error = '';
		try {
			list = await portal.get<PortalApproval[]>('/approvals');
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		}
	}
	$effect(() => {
		load();
	});

	let comments = $state<Record<string, string>>({});
	let busy = $state<{ id: string; decision: 'approve' | 'reject' } | null>(null);
	async function decide(a: PortalApproval, decision: 'approve' | 'reject') {
		busy = { id: a.id, decision };
		try {
			await portal.post(`/approvals/${a.id}`, { decision, comment: comments[a.id] ?? '' });
			toast.success(decision === 'approve' ? `Approved ${ticketNumber(a.number)}` : `Rejected ${ticketNumber(a.number)}`);
			await Promise.all([load(), loadMe(true)]);
		} catch (e) {
			toast.error(e);
		} finally {
			busy = null;
		}
	}
</script>

<svelte:head><title>Approvals · Support portal</title></svelte:head>

<div class="mx-auto max-w-3xl space-y-6">
	<div>
		<h1 class="text-2xl font-medium">Approvals</h1>
		<p class="text-muted mt-1 text-sm">Requests waiting for your go-ahead.</p>
	</div>

	{#if error}
		<div class="card"><ErrorState {error} onretry={load} /></div>
	{:else if !list}
		<div class="card p-4"><Skeleton lines={5} /></div>
	{:else if !list.length}
		<div class="card"><EmptyState icon={ShieldCheck} title="Nothing to approve" description="When the support team needs your approval, the request shows here and you get an email." /></div>
	{:else}
		<ul class="space-y-4">
			{#each list as a (a.id)}
				<li>
					<article class="card space-y-3 p-4" aria-labelledby="ap-{a.id}">
						<header>
							<p class="text-muted font-mono text-xs">{ticketNumber(a.number)}</p>
							<h2 id="ap-{a.id}" class="mt-0.5 font-medium break-words">
								{#if a.can_open}<a class="hover:underline" href="/portal/tickets/{a.ticket_id}">{a.subject}</a>{:else}{a.subject}{/if}
							</h2>
							<p class="text-muted mt-1 text-xs">Asked <time datetime={a.asked_at} title={datetime(a.asked_at)}>{ago(a.asked_at)}</time>{a.requested_by ? ` by ${a.requested_by}` : ''}{a.step > 1 ? ` · step ${a.step}` : ''}</p>
						</header>
						{#if a.description}
							<div class="bg-sunken max-h-60 overflow-auto rounded-md px-3 py-2"><Body body={a.description} format={a.format} ticketId={a.ticket_id} class="text-sm" /></div>
						{/if}
						<div>
							<label for="c-{a.id}" class="label">Comment <span class="text-muted font-normal">(optional)</span></label>
							<Textarea id="c-{a.id}" rows={2} maxlength={5000} bind:value={comments[a.id]} disabled={!!busy} />
						</div>
						<div class="flex flex-wrap justify-end gap-2">
							<Button icon={ThumbsDown} loading={busy?.id === a.id && busy.decision === 'reject'} disabled={!!busy} onclick={() => decide(a, 'reject')}>Reject</Button>
							<Button icon={ThumbsUp} variant="primary" loading={busy?.id === a.id && busy.decision === 'approve'} disabled={!!busy} onclick={() => decide(a, 'approve')}>Approve</Button>
						</div>
					</article>
				</li>
			{/each}
		</ul>
	{/if}
</div>
