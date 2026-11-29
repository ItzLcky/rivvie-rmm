<script lang="ts">
	import { Popover } from 'bits-ui';
	import { ArrowDown, ArrowUp, Columns3 } from '@lucide/svelte';
	import { prefs, setPref } from '#lib/prefs.svelte.js';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';

	/**
	 * Which columns the ticket list shows, and in what order. Hidden ids are the table's usual
	 * preference (`columns[table]`); the order is kept beside it (`columns["<table>:order"]`).
	 */
	let { table, columns, defaultHidden }: { table: string; columns: { id: string; label: string; hideable?: boolean }[]; defaultHidden: string[] } = $props();

	const orderKey = $derived(`${table}:order`);
	const hidden = $derived(new Set(prefs.columns?.[table] ?? defaultHidden));
	const ordered = $derived.by(() => {
		const order = prefs.columns?.[orderKey] ?? [];
		const at = (id: string) => {
			const i = order.indexOf(id);
			return i < 0 ? order.length + columns.findIndex((c) => c.id === id) : i;
		};
		return [...columns].sort((a, b) => at(a.id) - at(b.id));
	});

	function show(id: string, on: boolean) {
		const next = new Set(hidden);
		if (on) next.delete(id);
		else next.add(id);
		setPref('columns', { ...prefs.columns, [table]: [...next] });
	}
	function move(i: number, by: number) {
		const ids = ordered.map((c) => c.id);
		const j = i + by;
		if (j < 0 || j >= ids.length) return;
		[ids[i], ids[j]] = [ids[j], ids[i]];
		setPref('columns', { ...prefs.columns, [orderKey]: ids });
	}
	function reset() {
		const next = { ...prefs.columns };
		delete next[table];
		delete next[orderKey];
		setPref('columns', next);
	}
</script>

<Popover.Root>
	<Popover.Trigger>
		{#snippet child({ props })}<IconButton {...props} icon={Columns3} label="Columns" />{/snippet}
	</Popover.Trigger>
	<Popover.Portal>
		<Popover.Content align="end" sideOffset={4} collisionPadding={12} class="border-border bg-raised shadow-pop z-50 w-64 rounded-lg border p-1 text-sm outline-none">
			<div class="text-muted flex items-center justify-between px-2 pt-1.5 pb-1 text-xs font-medium">Columns<button class="link" onclick={reset}>Reset</button></div>
			<ul class="max-h-96 overflow-y-auto" aria-label="Columns">
				{#each ordered as c, i (c.id)}
					<li class="hover:bg-hover flex h-8 items-center gap-1 rounded-md pr-1 pl-2">
						<span class="min-w-0 flex-1">
							{#if c.hideable === false}<span class="pl-6">{c.label}</span>{:else}<Checkbox checked={!hidden.has(c.id)} onchange={(on) => show(c.id, on)}>{c.label}</Checkbox>{/if}
						</span>
						<IconButton icon={ArrowUp} label="Move {c.label} up" size="sm" tooltip={false} disabled={i === 0} onclick={() => move(i, -1)} />
						<IconButton icon={ArrowDown} label="Move {c.label} down" size="sm" tooltip={false} disabled={i === ordered.length - 1} onclick={() => move(i, 1)} />
					</li>
				{/each}
			</ul>
		</Popover.Content>
	</Popover.Portal>
</Popover.Root>
