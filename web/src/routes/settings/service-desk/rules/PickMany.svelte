<script lang="ts">
	import { X } from '@lucide/svelte';
	import Combobox, { type ComboItem } from '#lib/ui/Combobox.svelte';

	/** Several values from a list: a searchable picker and the chosen ones as removable chips. */
	let { value = $bindable([]), items, label, placeholder = 'Add…', id }: { value?: string[]; items: ComboItem[]; label: string; placeholder?: string; id?: string } = $props();

	let pick = $state('');
	const nameOf = (v: string) => items.find((i) => i.value === v)?.label ?? 'Removed';
	function add(v: string) {
		if (v && !value.includes(v)) value = [...value, v];
		pick = '';
	}
</script>

<div class="space-y-1.5">
	<Combobox {id} {label} {placeholder} items={items.filter((i) => !value.includes(i.value))} bind:value={pick} onchange={add} />
	{#if value.length}
		<ul class="flex flex-wrap gap-1.5" aria-label="{label}: chosen">
			{#each value as v (v)}
				<li class="bg-sunken border-border inline-flex items-center gap-1 rounded-md border py-0.5 pr-1 pl-2 text-xs">
					{nameOf(v)}
					<button type="button" class="text-muted hover:text-fg rounded p-0.5" aria-label="Remove {nameOf(v)}" onclick={() => (value = value.filter((x) => x !== v))}>
						<X class="size-3" />
					</button>
				</li>
			{/each}
		</ul>
	{/if}
</div>
