<script lang="ts">
	import { api } from '#lib/api.js';
	import { resource } from '#lib/resource.svelte.js';
	import { categoryOf } from '#lib/servicedesk/tickets.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { EmailSettings, StatusAudience, StatusNotifications } from '#lib/types.js';
	import Async from '#lib/ui/Async.svelte';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Select from '#lib/ui/Select.svelte';

	/** Per board and status: which email goes out on entering it, and to whom. */
	const res = resource(() => Promise.all([api.get<StatusNotifications[]>('/settings/email/status-notifications'), api.get<EmailSettings>('/settings/email')]));

	const audiences: { value: StatusAudience; label: string }[] = [
		{ value: 'contact', label: 'Contact' },
		{ value: 'cc', label: 'CC list' },
		{ value: 'owner', label: 'Owner' },
		{ value: 'resources', label: 'Resources' },
		{ value: 'team', label: 'Team' },
		{ value: 'followers', label: 'Followers' }
	];
	// Templates that make sense on a status change.
	const usable = (e: string) => !['client_message', 'follow_up', 'forward', 'reply'].includes(e);

	type Row = { template: string; who: StatusAudience[]; saved: string };
	let rows = $state<Record<string, Row>>({});
	let saving = $state<string | null>(null);
	const key = (r: Row) => `${r.template}|${[...r.who].sort().join(',')}`;
	$effect(() => {
		const [boards] = res.data ?? [[]];
		const next: Record<string, Row> = {};
		for (const b of boards)
			for (const s of b.statuses) {
				const r: Row = { template: s.rules[0]?.template_event ?? '', who: s.rules.map((x) => x.audience), saved: '' };
				r.saved = key(r);
				next[s.id] = r;
			}
		rows = next;
	});

	async function save(statusId: string, name: string) {
		const r = rows[statusId];
		saving = statusId;
		const rules = r.template ? r.who.map((audience) => ({ audience, template_event: r.template })) : [];
		if (await attempt(() => api.put(`/settings/email/status-notifications/${statusId}`, { rules }), `${name} saved.`)) r.saved = key(r);
		saving = null;
	}
</script>

<Async {res}>
	{#snippet children([boards, settings])}
		{#if !boards.length}
			<EmptyState title="No boards" description="Add a board under Service desk first." />
		{/if}
		<div class="space-y-4">
			{#each boards as b (b.board_id)}
				<section class="card" aria-labelledby="se-{b.board_id}">
					<header class="border-border border-b px-5 py-3">
						<h2 id="se-{b.board_id}" class="font-semibold">{b.board_name}</h2>
						<p class="text-muted text-xs">When a ticket enters a status, these people get the email. A reply that changes the status already reaches the contact and CC list.</p>
					</header>
					<ul class="divide-border divide-y">
						{#each b.statuses as s (s.id)}
							{@const r = rows[s.id]}
							{#if r}
								<li class="grid gap-2 px-5 py-3 text-sm md:grid-cols-[10rem_14rem_1fr_auto] md:items-center">
									<div class="flex flex-wrap items-center gap-1.5 font-medium">{s.name}<Badge tone={categoryOf(s.category).tone}>{categoryOf(s.category).label}</Badge></div>
									<Select
										aria-label="Email on entering {s.name}"
										class="w-full"
										bind:value={r.template}
										options={[{ value: '', label: 'No email' }, ...settings.templates.filter((t) => usable(t.event)).map((t) => ({ value: t.event, label: t.label }))]}
									/>
									<fieldset class="flex flex-wrap gap-x-3 gap-y-1" disabled={!r.template}>
										<legend class="sr-only">Send to</legend>
										{#each audiences as a (a.value)}
											<Checkbox
												checked={r.who.includes(a.value)}
												disabled={!r.template}
												onchange={(c: boolean) => (r.who = c ? [...r.who, a.value] : r.who.filter((x) => x !== a.value))}>{a.label}</Checkbox
											>
										{/each}
									</fieldset>
									<Button size="sm" variant={key(r) === r.saved ? 'ghost' : 'primary'} disabled={key(r) === r.saved || (!!r.template && !r.who.length)} loading={saving === s.id} onclick={() => save(s.id, s.name)}>Save</Button>
								</li>
							{/if}
						{/each}
					</ul>
				</section>
			{/each}
		</div>
	{/snippet}
</Async>
