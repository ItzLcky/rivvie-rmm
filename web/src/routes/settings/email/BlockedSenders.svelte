<script lang="ts">
	import { Ban, Trash2 } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { ago, datetime } from '#lib/format.js';
	import { resource } from '#lib/resource.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { BlockedSender } from '#lib/types.js';
	import Async from '#lib/ui/Async.svelte';
	import Button from '#lib/ui/Button.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Field from '#lib/ui/Field.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';

	/** Addresses and domains whose mail never opens or updates a ticket. */
	const res = resource(() => api.get<BlockedSender[]>('/settings/email/blocked-senders'));
	let pattern = $state('');
	let reason = $state('');
	let adding = $state(false);

	async function add(e: SubmitEvent) {
		e.preventDefault();
		adding = true;
		if (await attempt(() => api.post('/settings/email/blocked-senders', { pattern, reason }), `${pattern.trim()} blocked.`)) {
			pattern = '';
			reason = '';
			res.reload();
		}
		adding = false;
	}
	async function remove(b: BlockedSender) {
		if (await confirmAction({ title: `Unblock ${b.pattern}?`, message: 'Their mail opens and updates tickets again.', confirmLabel: 'Unblock' })) {
			if (await attempt(() => api.del(`/settings/email/blocked-senders/${b.id}`), `${b.pattern} unblocked.`)) res.reload();
		}
	}
</script>

<section class="card" aria-labelledby="bs-h">
	<header class="border-border border-b px-5 py-3">
		<h2 id="bs-h" class="font-semibold">Blocked senders</h2>
		<p class="text-muted text-xs">Mail from these is recorded and ignored. Block one address, or a whole domain as <code>*@example.com</code>. A triage ticket's request has a Block sender button too.</p>
	</header>
	<form class="border-border grid gap-3 border-b px-5 py-3 sm:grid-cols-[1fr_1fr_auto] sm:items-end" onsubmit={add}>
		<Field label="Address or domain" id="bs-pattern"><Input id="bs-pattern" bind:value={pattern} required placeholder="*@spam.example" maxlength={254} /></Field>
		<Field label="Why (optional)" id="bs-reason"><Input id="bs-reason" bind:value={reason} maxlength={200} placeholder="Newsletters" /></Field>
		<Button variant="primary" type="submit" icon={Ban} loading={adding} disabled={!pattern.trim()} class="sm:mb-px">Block</Button>
	</form>
	<Async {res} compact>
		{#snippet children(rows)}
			{#if rows.length}
				<ul class="divide-border divide-y">
					{#each rows as b (b.id)}
						<li class="flex items-center gap-3 px-5 py-2.5 text-sm">
							<div class="min-w-0 flex-1">
								<div class="truncate font-mono text-xs">{b.pattern}</div>
								<div class="text-muted truncate text-xs">{b.reason || 'No reason given'} · {b.created_by_name ?? 'Someone'}, <time datetime={b.created_at} title={datetime(b.created_at)}>{ago(b.created_at)}</time></div>
							</div>
							<IconButton icon={Trash2} size="sm" variant="danger-ghost" label="Unblock {b.pattern}" onclick={() => remove(b)} />
						</li>
					{/each}
				</ul>
			{:else}
				<EmptyState compact icon={Ban} title="Nobody is blocked" description="Mail from any address can open a ticket." />
			{/if}
		{/snippet}
	</Async>
</section>
