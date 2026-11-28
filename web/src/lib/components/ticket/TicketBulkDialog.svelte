<script lang="ts" module>
	export type BulkMode = 'board' | 'team' | 'category' | 'tags' | 'resources' | 'snooze' | 'parent' | 'merge' | 'reply' | 'resolve';
</script>

<script lang="ts">
	import { api } from '#lib/api.js';
	import { plural } from '#lib/format.js';
	import { inBatches } from '#lib/paged.svelte.js';
	import { categories as statusCategories, ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { snoozePresets, toLocalInput } from '#lib/servicedesk/core.svelte.js';
	import { attempt, toast } from '#lib/toast.svelte.js';
	import type { Page, Ticket, TicketMeta } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Modal from '#lib/ui/Modal.svelte';
	import Select from '#lib/ui/Select.svelte';

	/** One bulk change to the selected tickets, with what it needs to know. */
	let { mode, ids, known, meta, onclose, ondone }: { mode: BulkMode; ids: string[]; known: Ticket[]; meta: TicketMeta; onclose: () => void; ondone: () => void } = $props();

	const n = $derived(ids.length);
	const titles: Record<BulkMode, string> = {
		board: 'Move to a board', team: 'Set the team', category: 'Set the category', tags: 'Tags', resources: 'Resources', snooze: 'Snooze',
		parent: 'Make children of a ticket', merge: 'Merge into one ticket', reply: 'Reply to each', resolve: 'Close with a resolution'
	};

	let choice = $state('');
	let text = $state('');
	let add = $state(new Set<string>());
	let remove = $state(new Set<string>());
	let category = $state('resolved');
	let busy = $state(false);

	const flip = (set: Set<string>, id: string, on: boolean) => {
		const s = new Set(set);
		if (on) s.add(id);
		else s.delete(id);
		return s;
	};
	const catLabel = (id: string | null): string => {
		const c = meta.categories?.find((x) => x.id === id);
		return c ? [catLabel(c.parent_id), c.name].filter(Boolean).join(' › ') : '';
	};

	async function bulk(patch: Record<string, unknown>, done: string) {
		return attempt(() => inBatches(ids, 500, (slice) => api.post('/tickets/bulk', { ids: slice, ...patch })), done);
	}

	async function submit(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		let ok = false;
		switch (mode) {
			case 'board':
				ok = await bulk({ board_id: choice }, `Moved ${plural(n, 'ticket')}.`);
				break;
			case 'team':
				ok = await bulk({ team_id: choice || null }, `Set the team of ${plural(n, 'ticket')}.`);
				break;
			case 'category':
				ok = await bulk({ category_id: choice || null }, `Set the category of ${plural(n, 'ticket')}.`);
				break;
			case 'tags':
				ok = await bulk({ add_tags: [...add], remove_tags: [...remove] }, `Tags changed on ${plural(n, 'ticket')}.`);
				break;
			case 'resources':
				ok = await bulk({ add_resources: [...add], remove_resources: [...remove] }, `Resources changed on ${plural(n, 'ticket')}.`);
				break;
			case 'snooze':
				ok = await bulk({ follow_up_at: choice ? new Date(choice).toISOString() : null }, choice ? `Snoozed ${plural(n, 'ticket')}.` : `Woke ${plural(n, 'ticket')}.`);
				break;
			case 'parent': {
				const parent = await findTicket(text);
				if (parent) ok = await bulk({ parent_id: parent.id }, `${plural(n, 'ticket')} now children of ${ticketNumber(parent.number)}.`);
				break;
			}
			case 'merge':
				ok = await attempt(async () => {
					for (const id of ids.filter((x) => x !== choice)) await api.post(`/tickets/${id}/merge`, { into: choice });
				}, `Merged into ${ticketNumber(known.find((t) => t.id === choice)?.number ?? 0)}.`);
				break;
			case 'reply':
				ok = await bulk({ reply: text }, `Replied on ${plural(n, 'ticket')}.`);
				break;
			case 'resolve':
				ok = await bulk({ resolution: text, status_category: category }, `${category === 'closed' ? 'Closed' : 'Resolved'} ${plural(n, 'ticket')}.`);
				break;
		}
		busy = false;
		if (ok) {
			ondone();
			onclose();
		}
	}

	/** A ticket by its number. */
	async function findTicket(q: string): Promise<Ticket | null> {
		const num = Number(q.trim().replace(/^t-?/i, ''));
		if (!num) {
			toast.error(new Error('Enter a ticket number, like T-10423.'));
			return null;
		}
		const r = await api.get<Page<Ticket>>(`/tickets?view=all&q=${num}&limit=5`);
		const t = r.items.find((x) => x.number === num);
		if (!t) toast.error(new Error(`There is no ticket ${ticketNumber(num)} you can see.`));
		return t ?? null;
	}

	const ready = $derived(
		mode === 'board' ? !!choice
		: mode === 'tags' || mode === 'resources' ? add.size + remove.size > 0
		: mode === 'merge' ? !!choice && n > 1
		: mode === 'parent' || mode === 'reply' || mode === 'resolve' ? !!text.trim()
		: true
	);
	const presets = snoozePresets();
</script>

<Modal title={titles[mode]} description="{plural(n, 'selected ticket')}." {onclose} size="md">
	<form id="bulk-form" class="space-y-4" onsubmit={submit}>
		{#if mode === 'board'}
			<Field label="Board" id="bulk-board"><Select id="bulk-board" class="w-full" bind:value={choice} options={[{ value: '', label: 'Choose a board' }, ...meta.boards.map((b) => ({ value: b.id, label: b.name }))]} /></Field>
			<p class="text-muted text-xs">Each ticket keeps the kind of status it's in (new, open, waiting…) on the new board.</p>
		{:else if mode === 'team'}
			<Field label="Team" id="bulk-team"><Select id="bulk-team" class="w-full" bind:value={choice} options={[{ value: '', label: 'No team' }, ...meta.teams.map((t) => ({ value: t.id, label: t.name }))]} /></Field>
		{:else if mode === 'category'}
			<Field label="Category" id="bulk-cat">
				<Select id="bulk-cat" class="w-full" bind:value={choice} options={[{ value: '', label: 'No category' }, ...(meta.categories ?? []).filter((c) => !c.archived).map((c) => ({ value: c.id, label: catLabel(c.id) }))]} />
			</Field>
		{:else if mode === 'tags' || mode === 'resources'}
			{@const opts = mode === 'tags' ? (meta.tags ?? []).map((t) => ({ id: t.id, name: t.name })) : meta.technicians.map((t) => ({ id: t.id, name: t.name }))}
			<table class="w-full text-sm">
				<thead><tr class="text-muted text-xs"><th class="py-1 text-left font-medium">{mode === 'tags' ? 'Tag' : 'Technician'}</th><th class="w-16 font-medium">Add</th><th class="w-16 font-medium">Remove</th></tr></thead>
				<tbody>
					{#each opts as o (o.id)}
						<tr class="border-border border-t">
							<td class="py-1.5">{o.name}</td>
							<td class="text-center"><span class="inline-flex"><Checkbox label="Add {o.name}" checked={add.has(o.id)} onchange={(on) => ((add = flip(add, o.id, on)), on && (remove = flip(remove, o.id, false)))} /></span></td>
							<td class="text-center"><span class="inline-flex"><Checkbox label="Remove {o.name}" checked={remove.has(o.id)} onchange={(on) => ((remove = flip(remove, o.id, on)), on && (add = flip(add, o.id, false)))} /></span></td>
						</tr>
					{:else}
						<tr><td class="text-muted py-3" colspan="3">{mode === 'tags' ? 'No tags yet: make them under Settings → Tags.' : 'No technicians.'}</td></tr>
					{/each}
				</tbody>
			</table>
		{:else if mode === 'snooze'}
			<div class="flex flex-wrap gap-2">
				{#each presets as p (p.value)}<Button size="sm" onclick={() => (choice = toLocalInput(p.at.toISOString()))}>{p.label}</Button>{/each}
				<Button size="sm" variant="ghost" onclick={() => (choice = '')}>Wake them</Button>
			</div>
			<Field label="Until" id="bulk-until"><Input id="bulk-until" type="datetime-local" bind:value={choice} /></Field>
		{:else if mode === 'parent'}
			<Field label="Parent ticket" id="bulk-parent" hint="Its number, like T-10423. It must belong to the same client."><Input id="bulk-parent" bind:value={text} placeholder="T-" /></Field>
		{:else if mode === 'merge'}
			{#if n < 2}
				<p class="text-muted text-sm">Select two or more tickets to merge.</p>
			{:else}
				<fieldset class="space-y-1.5">
					<legend class="mb-1 text-sm font-medium">Keep this one; the others move into it</legend>
					{#each ids as id (id)}
						{@const t = known.find((x) => x.id === id)}
						<label class="hover:bg-hover flex items-center gap-2 rounded-md px-2 py-1.5 text-sm">
							<input type="radio" name="merge-into" value={id} bind:group={choice} />
							{#if t}<span class="text-muted font-mono text-xs">{ticketNumber(t.number)}</span><span class="truncate">{t.subject}</span>{:else}<span class="text-muted">A ticket on another page</span>{/if}
						</label>
					{/each}
				</fieldset>
			{/if}
		{:else if mode === 'reply'}
			<Field label="Reply" id="bulk-reply" hint="Sent to each ticket's contact, as its own reply."><textarea id="bulk-reply" class="control w-full" rows="6" bind:value={text}></textarea></Field>
		{:else if mode === 'resolve'}
			<Field label="Resolution" id="bulk-res" hint="Set on each ticket and emailed to its contact."><textarea id="bulk-res" class="control w-full" rows="5" bind:value={text}></textarea></Field>
			<Field label="Then" id="bulk-then"><Select id="bulk-then" class="w-full" bind:value={category} options={statusCategories.filter((c) => c.value === 'resolved' || c.value === 'closed').map((c) => ({ value: c.value, label: `Move to ${c.label}` }))} /></Field>
		{/if}
	</form>
	{#snippet footer()}
		<Button variant="ghost" onclick={onclose}>Cancel</Button>
		<Button variant="primary" type="submit" form="bulk-form" loading={busy} disabled={!ready}>Apply to {plural(n, 'ticket')}</Button>
	{/snippet}
</Modal>
