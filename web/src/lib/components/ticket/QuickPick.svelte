<script lang="ts">
	import { cx } from '#lib/format.js';
	import Modal from '#lib/ui/Modal.svelte';

	/** A short list to pick from by keyboard (arrows, Enter, or the option's number). */
	let {
		title,
		options,
		current,
		onpick,
		onclose
	}: { title: string; options: { value: string; label: string }[]; current?: string; onpick: (value: string) => void; onclose: () => void } = $props();

	let list = $state<HTMLElement | null>(null);
	$effect(() => {
		const start = Math.max(0, options.findIndex((o) => o.value === current));
		setTimeout(() => list?.querySelectorAll<HTMLButtonElement>('button')[start]?.focus(), 30);
	});
	function onkeydown(e: KeyboardEvent) {
		const buttons = [...(list?.querySelectorAll<HTMLButtonElement>('button') ?? [])];
		const i = buttons.indexOf(document.activeElement as HTMLButtonElement);
		if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
			e.preventDefault();
			buttons[(i + (e.key === 'ArrowDown' ? 1 : buttons.length - 1)) % buttons.length]?.focus();
		} else if (/^[1-9]$/.test(e.key) && options[Number(e.key) - 1]) {
			e.preventDefault();
			onpick(options[Number(e.key) - 1].value);
		}
	}
</script>

<Modal {title} {onclose} size="sm">
	<!-- svelte-ignore a11y_no_static_element_interactions -->
	<div bind:this={list} class="flex flex-col gap-0.5" onkeydown={onkeydown}>
		{#each options as o, i (o.value)}
			<button class={cx('hover:bg-hover focus-visible:bg-hover flex h-9 items-center gap-3 rounded-md px-2 text-left outline-none', o.value === current && 'text-accent font-medium')} onclick={() => onpick(o.value)}>
				<span class="text-subtle w-4 text-xs tabular">{i < 9 ? i + 1 : ''}</span>{o.label}{#if o.value === current}<span class="text-muted ml-auto text-xs">current</span>{/if}
			</button>
		{/each}
	</div>
</Modal>
