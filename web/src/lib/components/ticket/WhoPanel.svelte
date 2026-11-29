<script lang="ts">
	import { Building2, KeyRound, Mail, Phone, Star, UserRound, X } from '@lucide/svelte';
	import { ago } from '#lib/format.js';
	import { clients } from '#lib/scope.svelte.js';
	import { allowed, session } from '#lib/session.svelte.js';
	import type { Contact, TicketDetail } from '#lib/types.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Select from '#lib/ui/Select.svelte';

	/** Who the ticket is for: the client card (site, address, contract, SLA, vault) and the contact card (details, portal, CC). */
	let {
		t,
		tech,
		contacts,
		onpatch
	}: { t: TicketDetail; tech: boolean; contacts: Contact[]; onpatch: (body: Record<string, unknown>, done?: string) => void } = $props();

	const editable = $derived(tech && !t.merged_into);
	const c = $derived(t.contact);
	let changingClient = $state(false);
	let changingContact = $state(false);

	let ccDraft = $state('');
	function addCc(e?: Event) {
		e?.preventDefault();
		const add = ccDraft.split(/[\s,;]+/).map((x) => x.trim()).filter(Boolean);
		if (!add.length) return;
		ccDraft = '';
		onpatch({ cc: [...t.cc, ...add] });
	}
</script>

<section class="card" aria-labelledby="who-client-h">
	<header class="panel-head">
		<h2 id="who-client-h" class="panel-title flex min-w-0 items-center gap-2"><Building2 class="text-muted size-4 shrink-0" aria-hidden="true" /><span class="truncate">{t.client_name ?? 'No client'}</span></h2>
		{#if editable}<Button size="xs" variant="ghost" onclick={() => (changingClient = !changingClient)}>{changingClient ? 'Done' : 'Change'}</Button>{/if}
	</header>
	<div class="space-y-2 px-4 py-3 text-sm">
		{#if changingClient}
			{#key `${clients.list.length}:${t.client_id}`}
				<Combobox
					label="Client"
					value={t.client_id ?? ''}
					clearable={session.user?.client_ids === null}
					placeholder="Choose a client…"
					items={clients.list.map((x) => ({ value: x.id, label: x.name }))}
					onchange={(v) => {
						changingClient = false;
						if (v !== (t.client_id ?? '')) onpatch({ client_id: v || null });
					}}
				/>
			{/key}
		{/if}
		{#if t.client_id}
			<dl class="dl text-xs">
				{#if t.site_name}<dt>Site</dt><dd>{t.site_name}</dd>{/if}
				{#if t.client?.billing_address}<dt>Address</dt><dd class="whitespace-pre-line">{t.client.billing_address}</dd>{/if}
				<dt>Contract</dt><dd>{t.contract_name ?? (t.contracts.length ? `${t.contracts.length} active, none chosen` : 'None')}</dd>
				<dt>SLA</dt><dd>{t.sla_policy_name ?? t.client?.sla_policy_name ?? 'None'}</dd>
			</dl>
			<div class="flex flex-wrap gap-x-3 gap-y-1 text-xs">
				<a class="link" href="/clients/{t.client_id}">Client page</a>
				<a class="link" href="/clients/{t.client_id}?tab=tickets">Tickets</a>
				{#if allowed('vault.read')}<a class="link inline-flex items-center gap-1" href="/clients/{t.client_id}?tab=passwords"><KeyRound class="size-3" aria-hidden="true" />Passwords</a>{/if}
			</div>
		{:else}
			<p class="text-muted text-xs">Triage: choose a client to file it.</p>
		{/if}
	</div>
</section>

<section class="card" aria-labelledby="who-contact-h">
	<header class="panel-head">
		<h2 id="who-contact-h" class="panel-title flex min-w-0 items-center gap-2">
			<UserRound class="text-muted size-4 shrink-0" aria-hidden="true" />
			<span class="truncate">{c?.name ?? (t.requester_name || 'No contact')}</span>
			{#if c?.vip}<Badge tone="warning" icon={Star}>VIP</Badge>{/if}
		</h2>
		{#if editable && t.client_id}<Button size="xs" variant="ghost" onclick={() => (changingContact = !changingContact)}>{changingContact ? 'Done' : 'Change'}</Button>{/if}
	</header>
	<div class="space-y-2 px-4 py-3 text-sm">
		{#if changingContact}
			<Select
				aria-label="Contact"
				class="w-full"
				value={t.contact_id ?? ''}
				onchange={(e) => {
					changingContact = false;
					onpatch({ contact_id: e.currentTarget.value || null });
				}}
				options={[{ value: '', label: 'No contact' }, ...contacts.map((x) => ({ value: x.id, label: x.email ? `${x.name} <${x.email}>` : x.name }))]}
			/>
		{/if}
		{#if c}
			{#if c.job_title || c.is_primary}<p class="text-muted text-xs">{[c.job_title, c.is_primary ? 'Primary contact' : ''].filter(Boolean).join(' · ')}</p>{/if}
			<ul class="space-y-1 text-xs">
				{#if c.email}<li class="flex min-w-0 items-center gap-1.5"><Mail class="text-muted size-3.5 shrink-0" aria-hidden="true" /><a class="link truncate" href="mailto:{c.email}">{c.email}</a></li>{/if}
				{#if c.phone}<li class="flex items-center gap-1.5"><Phone class="text-muted size-3.5 shrink-0" aria-hidden="true" /><a class="link" href="tel:{c.phone}">{c.phone}</a></li>{/if}
				<li class="text-muted">
					{#if c.portal_enabled}Portal: {c.portal_last_login_at ? `last signed in ${ago(c.portal_last_login_at)}` : 'invited, not signed in yet'}{:else}No portal access{/if}
				</li>
			</ul>
		{:else if t.requester_email}
			<p class="text-muted text-xs break-all">{t.requester_email}</p>
		{/if}
		{#if editable || t.cc.length}
			<div class="border-border border-t pt-2">
				<p class="label text-xs">CC</p>
				{#if t.cc.length}
					<ul class="mb-2 flex flex-wrap gap-1.5">
						{#each t.cc as a (a)}
							<li class="bg-sunken border-border inline-flex h-7 max-w-full items-center gap-1 rounded-md border pr-1 pl-2 text-xs">
								<span class="truncate">{a}</span>{#if editable}<IconButton size="sm" icon={X} label="Remove {a}" class="size-5" onclick={() => onpatch({ cc: t.cc.filter((x) => x !== a) })} />{/if}
							</li>
						{/each}
					</ul>
				{/if}
				{#if editable}
					<form class="flex gap-2" onsubmit={addCc}>
						<Input aria-label="Add a CC address" type="text" class="h-8 min-w-0 flex-1" bind:value={ccDraft} placeholder="name@example.com" autocomplete="off" />
						<Button size="sm" type="submit" disabled={!ccDraft.trim()}>Add</Button>
					</form>
				{/if}
			</div>
		{/if}
	</div>
</section>
