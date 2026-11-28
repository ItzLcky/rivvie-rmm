<script lang="ts">
	import { Route } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { resource } from '#lib/resource.svelte.js';
	import { categoryOf, ticketMeta } from '#lib/servicedesk/tickets.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import Async from '#lib/ui/Async.svelte';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import ServiceDeskNav from '../ServiceDeskNav.svelte';

	type Moves = { transitions: { board_id: string; from_status_id: string; to_status_id: string }[]; approval_holds: string[] };
	const meta = resource(() => ticketMeta(true));
	let boardId = $state('');
	const board = $derived(meta.data?.boards.find((b) => b.id === boardId) ?? meta.data?.boards[0]);
	const saved = resource(() => (board ? api.get<Moves>(`/board-transitions?board_id=${board.id}`) : Promise.resolve({ transitions: [], approval_holds: [] } as Moves)));
	$effect(() => {
		if (board) saved.reload();
	});

	// The draft: allowed moves as "from>to", holds as status ids; `limited` off means any move.
	let limited = $state(false);
	let moves = $state(new Set<string>());
	let holds = $state(new Set<string>());
	let loadedFor = $state('');
	$effect(() => {
		const s = saved.data;
		if (!s || !board || loadedFor === board.id + JSON.stringify(s)) return;
		loadedFor = board.id + JSON.stringify(s);
		limited = s.transitions.length > 0;
		moves = new Set(s.transitions.map((t) => `${t.from_status_id}>${t.to_status_id}`));
		holds = new Set(s.approval_holds);
	});
	function setLimited(on: boolean) {
		limited = on;
		// Starting from "everything allowed" is easier to trim than an empty grid.
		if (on && !moves.size && board) moves = new Set(board.statuses.flatMap((a) => board.statuses.filter((b) => b.id !== a.id).map((b) => `${a.id}>${b.id}`)));
	}
	function toggle(key: string, on: boolean) {
		const next = new Set(moves);
		if (on) next.add(key);
		else next.delete(key);
		moves = next;
	}
	function toggleHold(id: string, on: boolean) {
		const next = new Set(holds);
		if (on) next.add(id);
		else next.delete(id);
		holds = next;
	}
	let saving = $state(false);
	async function save() {
		if (!board) return;
		const transitions = limited ? [...moves].map((k) => ({ from_status_id: k.split('>')[0], to_status_id: k.split('>')[1] })) : [];
		saving = true;
		const ok = await attempt(() => api.put(`/boards/${board.id}/transitions`, { transitions, approval_holds: [...holds] }), `${board.name} saved.`);
		saving = false;
		if (ok) {
			saved.reload();
			ticketMeta(true);
		}
	}
</script>

<ServiceDeskNav />
<div class="max-w-4xl space-y-5">
	<section class="card" aria-labelledby="tr-h">
		<header class="border-border flex flex-wrap items-center justify-between gap-3 border-b px-5 py-3">
			<div>
				<h2 id="tr-h" class="font-semibold">Status transitions</h2>
				<p class="text-muted text-xs">Which status a ticket can move to from each one. Admins and rules can always make any move.</p>
			</div>
		</header>
		<Async res={meta} compact>
			{#snippet children(m)}
				{#if !m.boards.length || !board}
					<EmptyState compact icon={Route} title="No boards" description="Add a board under Setup first." />
				{:else}
					<div class="space-y-4 px-5 py-4">
						<Field label="Board" id="tr-board">
							<Select id="tr-board" class="sm:w-72" bind:value={() => board.id, (v) => (boardId = v)} options={m.boards.map((b) => ({ value: b.id, label: b.name }))} />
						</Field>
						<Switch checked={limited} onchange={setLimited}>Limit the moves on this board</Switch>
						<ul class="divide-border border-border divide-y rounded-md border">
							{#each board.statuses as from (from.id)}
								<li class="space-y-2 px-4 py-3">
									<div class="flex flex-wrap items-center gap-2">
										<span class="font-medium">{from.name}</span>
										<Badge tone={categoryOf(from.category).tone}>{categoryOf(from.category).label}</Badge>
										<span class="ml-auto"><Checkbox checked={holds.has(from.id)} onchange={(on: boolean) => toggleHold(from.id, on)}>Hold here until approved</Checkbox></span>
									</div>
									{#if limited}
										<fieldset>
											<legend class="text-muted mb-1 text-xs">Can move to</legend>
											<div class="grid grid-cols-2 gap-1.5 sm:grid-cols-4">
												{#each board.statuses.filter((s) => s.id !== from.id) as to (to.id)}
													<Checkbox checked={moves.has(`${from.id}>${to.id}`)} onchange={(on: boolean) => toggle(`${from.id}>${to.id}`, on)}>{to.name}</Checkbox>
												{/each}
											</div>
										</fieldset>
									{/if}
								</li>
							{/each}
						</ul>
						<p class="text-muted text-xs">A held ticket can't leave that status while it waits for approval, or before one is asked for when its type needs it.</p>
						<div class="flex justify-end"><Button variant="primary" loading={saving} onclick={save}>Save</Button></div>
					</div>
				{/if}
			{/snippet}
		</Async>
	</section>
</div>
