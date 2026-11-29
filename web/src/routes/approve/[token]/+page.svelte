<script lang="ts">
	import { page } from '$app/state';
	import { onMount } from 'svelte';
	import { CircleCheck, CircleX } from '@lucide/svelte';
	import favicon from '#lib/assets/favicon.svg';
	import Button from '#lib/ui/Button.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	// The one-click approval page from the approval_request mail. No session: the token is the
	// key. The link preselects the decision, but nothing is decided until the button is pressed
	// (mail scanners open links).
	type Info = { number: number; subject: string; approver_name: string; step: number; state: string; description: string; expired: boolean; company_name: string };
	const token = $derived(page.params.token ?? '');
	let info = $state<Info | null>(null);
	let missing = $state(false);
	let error = $state('');
	let decision = $state<'approve' | 'reject'>(page.url.searchParams.get('decision') === 'reject' ? 'reject' : 'approve');
	let comment = $state('');
	let busy = $state(false);
	let done = $state<'approved' | 'rejected' | null>(null);

	async function call<T>(method: string, body?: unknown): Promise<T> {
		const r = await fetch(`/api/approve/${encodeURIComponent(token)}`, { method, headers: body ? { 'content-type': 'application/json' } : {}, body: body ? JSON.stringify(body) : undefined });
		const j = await r.json().catch(() => ({}));
		if (r.status === 404) missing = true;
		if (!r.ok) throw new Error(j.error ?? `${r.status}`);
		return j as T;
	}
	onMount(async () => {
		try {
			info = await call<Info>('GET');
		} catch (e) {
			if (!missing) error = e instanceof Error ? e.message : String(e);
		}
	});
	async function send(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		error = '';
		try {
			const r = await call<{ state: 'approved' | 'rejected' }>('POST', { decision, comment: comment.trim() });
			done = r.state;
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = false;
		}
	}
	const closed = $derived(!!info && (info.state !== 'pending' || info.expired));
</script>

<svelte:head>
	<title>Approval · {info?.company_name || 'Support'}</title>
</svelte:head>

<div class="bg-surface flex min-h-dvh flex-col items-center justify-center px-4 py-10">
	<main class="w-full max-w-lg">
		<div class="mb-6 flex items-center gap-2.5">
			<img src={favicon} alt="" class="size-8" />
			<span class="text-[0.9375rem] font-semibold tracking-tight">{info?.company_name ? `${info.company_name} support` : 'Support'}</span>
		</div>
		<div class="card p-6 sm:p-8">
			{#if missing}
				<h1 class="text-2xl font-medium">Link not valid</h1>
				<p class="text-muted mt-2 text-sm">This approval link was already used or isn't valid. If you still need to decide, ask whoever sent it for a new one.</p>
			{:else if !info}
				{#if error}<p class="text-danger text-sm" role="alert">{error}</p>{:else}<p class="text-muted flex items-center gap-2 text-sm" role="status"><Spinner />Loading…</p>{/if}
			{:else if done}
				<div role="status">
					<div class="mb-4 flex size-11 items-center justify-center rounded-lg {done === 'approved' ? 'bg-success-soft text-success' : 'bg-danger-soft text-danger'}">
						{#if done === 'approved'}<CircleCheck class="size-5" aria-hidden="true" />{:else}<CircleX class="size-5" aria-hidden="true" />{/if}
					</div>
					<h1 class="text-2xl font-medium">{done === 'approved' ? 'Approved' : 'Rejected'}</h1>
					<p class="text-muted mt-2 text-sm">Thanks, {info.approver_name}. We've noted it on ticket <span class="font-mono">T-{info.number}</span>.</p>
				</div>
			{:else if closed}
				<h1 class="text-2xl font-medium">{info.expired && info.state === 'pending' ? 'This link has expired' : 'Already decided'}</h1>
				<p class="text-muted mt-2 text-sm">Ticket <span class="font-mono">T-{info.number}</span>: {info.subject}</p>
			{:else}
				<h1 class="text-2xl font-medium">Your approval is needed</h1>
				<p class="text-muted mt-2 text-sm">Ticket <span class="font-mono">T-{info.number}</span>: <span class="text-fg font-medium break-words">{info.subject}</span></p>
				{#if info.description}<p class="bg-sunken mt-4 max-h-60 overflow-y-auto rounded-md p-3 text-sm whitespace-pre-wrap">{info.description}</p>{/if}
				<form class="mt-6 space-y-4" onsubmit={send}>
					<fieldset class="grid grid-cols-2 gap-3">
						<legend class="sr-only">Your decision</legend>
						{#each [{ v: 'approve' as const, label: 'Approve' }, { v: 'reject' as const, label: 'Reject' }] as o (o.v)}
							<label class="border-border-strong has-[:checked]:border-accent has-[:checked]:bg-accent-soft flex cursor-pointer items-center justify-center gap-2 rounded-md border-2 px-3 py-3 font-semibold">
								<input type="radio" name="decision" value={o.v} bind:group={decision} class="accent-[var(--color-accent)]" />
								{o.label}
							</label>
						{/each}
					</fieldset>
					<Field label="Comment (optional)" id="ap-comment"><Textarea id="ap-comment" rows={3} maxlength={5000} bind:value={comment} /></Field>
					{#if error}<p class="bg-danger-soft text-danger rounded-md px-3 py-2 text-sm" role="alert">{error}</p>{/if}
					<div class="flex justify-end"><Button variant={decision === 'approve' ? 'primary' : 'danger'} type="submit" loading={busy}>{decision === 'approve' ? 'Approve' : 'Reject'}</Button></div>
				</form>
			{/if}
		</div>
	</main>
</div>
