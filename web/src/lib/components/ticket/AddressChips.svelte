<script lang="ts">
	import { X } from '@lucide/svelte';
	import { looksLikeEmail } from '#lib/servicedesk/comms.svelte.js';
	import { toast } from '#lib/toast.svelte.js';

	/** Email addresses as removable chips with a field to add more (Enter, comma or leaving the field). */
	let {
		values = $bindable([]),
		label,
		placeholder = 'Add an address',
		max = 20
	}: { values?: string[]; label: string; placeholder?: string; max?: number } = $props();

	let draft = $state('');
	const uid = $props.id();

	function add() {
		const parts = draft.split(/[,;\s]+/).map((s) => s.trim().toLowerCase()).filter(Boolean);
		if (!parts.length) return;
		const bad = parts.find((p) => !looksLikeEmail(p));
		if (bad) {
			toast.error(`${bad} isn't an email address`);
			return;
		}
		const next = [...values];
		for (const p of parts) if (!next.includes(p)) next.push(p);
		if (next.length > max) {
			toast.error(`At most ${max} addresses`);
			return;
		}
		values = next;
		draft = '';
	}

	function keydown(e: KeyboardEvent) {
		if (e.key === 'Enter' || e.key === ',' || e.key === ';') {
			e.preventDefault();
			add();
		} else if (e.key === 'Backspace' && !draft && values.length) {
			values = values.slice(0, -1);
		}
	}
</script>

<div class="flex min-w-0 flex-1 flex-wrap items-center gap-1">
	{#each values as v (v)}
		<span class="bg-sunken border-border inline-flex h-6 max-w-full items-center gap-1 rounded-full border pr-0.5 pl-2 text-xs">
			<span class="truncate">{v}</span>
			<button type="button" class="text-muted hover:text-fg hover:bg-hover inline-flex size-5 items-center justify-center rounded-full" aria-label="Remove {v}" onclick={() => (values = values.filter((x) => x !== v))}>
				<X class="size-3" aria-hidden="true" />
			</button>
		</span>
	{/each}
	<label for="{uid}-in" class="sr-only">{label}</label>
	<input
		id="{uid}-in"
		type="email"
		multiple
		class="placeholder:text-muted h-6 min-w-32 flex-1 bg-transparent text-xs outline-none"
		{placeholder}
		bind:value={draft}
		onkeydown={keydown}
		onblur={add}
		autocomplete="off"
	/>
</div>
