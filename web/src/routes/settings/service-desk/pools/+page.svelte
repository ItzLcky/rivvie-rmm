<script lang="ts">
	import { Pencil, Plus, Trash2, UsersRound } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { datetime, plural } from '#lib/format.js';
	import { resource } from '#lib/resource.svelte.js';
	import { ticketMeta } from '#lib/servicedesk/tickets.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { AssignmentPool } from '#lib/types.js';
	import Async from '#lib/ui/Async.svelte';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Field from '#lib/ui/Field.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Modal from '#lib/ui/Modal.svelte';
	import Select from '#lib/ui/Select.svelte';
	import ServiceDeskNav from '../ServiceDeskNav.svelte';
	import PickMany from '../rules/PickMany.svelte';

	const pools = resource(() => api.get<AssignmentPool[]>('/assignment-pools'));
	const meta = resource(() => ticketMeta(true));
	const schedules = resource(() => api.get<{ id: string; name: string }[]>('/oncall/schedules').catch(() => []));
	const methods = [
		{ value: 'round_robin', label: 'Round robin', hint: 'Each new ticket goes to the next person in turn.' },
		{ value: 'least_open', label: 'Fewest open tickets', hint: 'The person with the fewest open tickets gets it.' },
		{ value: 'on_call', label: 'Whoever is on call', hint: "The schedule's on-call person, else the one with the fewest open tickets." }
	] as const;

	type Draft = { id: string | null; name: string; team_id: string; method: AssignmentPool['method']; schedule_id: string; skip_away: boolean; max_open: string; board_ids: string[] };
	let draft = $state<Draft | null>(null);
	let saving = $state(false);

	function edit(p?: AssignmentPool) {
		draft = {
			id: p?.id ?? null, name: p?.name ?? '', team_id: p?.team_id ?? '', method: p?.method ?? 'round_robin', schedule_id: p?.schedule_id ?? '',
			skip_away: p?.skip_away ?? true, max_open: p?.max_open ? String(p.max_open) : '', board_ids: [...(p?.board_ids ?? [])]
		};
	}
	async function save(e: SubmitEvent) {
		e.preventDefault();
		const d = draft!;
		const body = { name: d.name, team_id: d.team_id || null, method: d.method, schedule_id: d.schedule_id || null, skip_away: d.skip_away, max_open: d.max_open ? Number(d.max_open) : null, board_ids: d.board_ids };
		saving = true;
		const ok = await attempt(() => (d.id ? api.put(`/assignment-pools/${d.id}`, body) : api.post('/assignment-pools', body)), `${d.name} saved.`);
		saving = false;
		if (ok) {
			draft = null;
			pools.reload();
			ticketMeta(true);
		}
	}
	async function remove(p: AssignmentPool) {
		const ok = await confirmAction({ title: `Delete ${p.name}?`, message: 'Boards and rules that use it stop assigning from it.', confirmLabel: 'Delete pool', danger: true });
		if (ok && (await attempt(() => api.del(`/assignment-pools/${p.id}`), `${p.name} deleted.`))) pools.reload();
	}
	const boardName = (id: string) => meta.data?.boards.find((b) => b.id === id)?.name ?? 'Removed board';
</script>

<ServiceDeskNav />
<div class="max-w-4xl space-y-5">
	<section class="card" aria-labelledby="pools-h">
		<header class="border-border flex flex-wrap items-center justify-between gap-3 border-b px-5 py-3">
			<div>
				<h2 id="pools-h" class="font-semibold">Assignment pools</h2>
				<p class="text-muted text-xs">Hand new tickets to a team's members automatically: as a board's default, or from a rule. People marked away are skipped.</p>
			</div>
			<Button variant="primary" icon={Plus} onclick={() => edit()}>Add pool</Button>
		</header>
		<Async res={pools} compact>
			{#snippet children(list)}
				{#if list.length}
					<ul class="divide-border divide-y">
						{#each list as p (p.id)}
							<li class="flex items-start gap-3 px-5 py-3 text-sm">
								<div class="min-w-0 flex-1 space-y-1">
									<div class="flex flex-wrap items-center gap-2 font-medium">
										{p.name}
										<Badge tone="neutral">{methods.find((m) => m.value === p.method)?.label}</Badge>
										{#if p.max_open}<Badge tone="neutral">Up to {p.max_open} open each</Badge>{/if}
									</div>
									<div class="text-muted text-xs">
										{p.team_name ? `Team ${p.team_name}` : 'No team: nobody to pick'}
										{#if p.board_ids.length}· Default for {p.board_ids.map(boardName).join(', ')}{/if}
									</div>
									{#if p.members.length}
										<ul class="flex flex-wrap gap-1.5" aria-label="Members">
											{#each p.members as m (m.id)}
												<li class="bg-sunken border-border rounded-md border px-2 py-0.5 text-xs" title={m.away_until ? `Away until ${datetime(m.away_until)}` : undefined}>
													{m.name} · {plural(m.open, 'open')}{#if m.away_until}<span class="text-warning"> · away</span>{/if}{#if m.id === p.last_user_id && p.method === 'round_robin'}<span class="text-muted"> · last</span>{/if}
												</li>
											{/each}
										</ul>
									{/if}
								</div>
								<IconButton icon={Pencil} size="sm" label="Edit {p.name}" onclick={() => edit(p)} />
								<IconButton icon={Trash2} size="sm" variant="danger-ghost" label="Delete {p.name}" onclick={() => remove(p)} />
							</li>
						{/each}
					</ul>
				{:else}
					<EmptyState compact icon={UsersRound} title="No pools" description="For example: Tier 1 takes turns on the Help desk board." />
				{/if}
			{/snippet}
		</Async>
	</section>
</div>

{#if draft}
	{@const d = draft}
	<Modal title={d.id ? `Edit ${d.name}` : 'Add pool'} onclose={() => (draft = null)}>
		<form id="pool-form" class="space-y-4" onsubmit={save}>
			<Field label="Name" id="pool-name" required><Input id="pool-name" bind:value={d.name} required maxlength={80} /></Field>
			<Field label="Team" id="pool-team" hint="Its members are the people the pool picks from (Setup → Teams).">
				<Select id="pool-team" bind:value={d.team_id} options={[{ value: '', label: 'Choose a team…' }, ...(meta.data?.teams ?? []).map((t) => ({ value: t.id, label: t.name }))]} />
			</Field>
			<Field label="How to pick" id="pool-method" hint={methods.find((m) => m.value === d.method)?.hint}>
				<Select id="pool-method" bind:value={d.method} options={methods.map((m) => ({ value: m.value, label: m.label }))} />
			</Field>
			{#if d.method === 'on_call'}
				<Field label="On-call schedule" id="pool-schedule" required>
					<Select id="pool-schedule" bind:value={d.schedule_id} options={[{ value: '', label: 'Choose a schedule…' }, ...(schedules.data ?? []).map((s) => ({ value: s.id, label: s.name }))]} />
				</Field>
			{/if}
			<Field label="Most open tickets per person" id="pool-cap" hint="Empty: no limit.">
				<Input id="pool-cap" type="number" min={1} max={10000} class="w-32" bind:value={d.max_open} />
			</Field>
			<Checkbox checked={d.skip_away} onchange={(on: boolean) => (d.skip_away = on)}>Skip people marked away</Checkbox>
			<Field label="Default for boards" id="pool-boards" hint="New tickets on these boards without an owner get one from this pool.">
				<PickMany id="pool-boards" label="Boards" placeholder="Add a board…" items={(meta.data?.boards ?? []).map((b) => ({ value: b.id, label: b.name }))} bind:value={d.board_ids} />
			</Field>
		</form>
		{#snippet footer()}
			<Button onclick={() => (draft = null)}>Cancel</Button>
			<Button variant="primary" type="submit" form="pool-form" loading={saving}>Save</Button>
		{/snippet}
	</Modal>
{/if}
