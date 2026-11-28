<script lang="ts">
	import { cx } from '#lib/format.js';
	import { initials } from '#lib/servicedesk/workspace.svelte.js';
	import Tooltip from '#lib/ui/Tooltip.svelte';

	/** A person's initials in a circle, with their name (and `note`) as the tooltip. `live` rings it: they're on the ticket now. */
	let { name, note, live = false, size = 'md' }: { name: string; note?: string; live?: boolean; size?: 'sm' | 'md' } = $props();
	const label = $derived(note ? `${name}, ${note}` : name);
</script>

<Tooltip text={label}>
	{#snippet trigger(props)}
		<span
			{...props}
			role="img"
			aria-label={label}
			class={cx(
				'bg-accent-soft text-accent-ink ring-raised inline-flex shrink-0 items-center justify-center rounded-full font-semibold ring-2 select-none',
				size === 'sm' ? 'size-6 text-[10px]' : 'size-7 text-[11px]',
				live && 'outline-success outline-2 outline-offset-1'
			)}>{initials(name)}</span
		>
	{/snippet}
</Tooltip>
