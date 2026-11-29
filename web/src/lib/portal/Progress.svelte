<script lang="ts">
	import { Check } from '@lucide/svelte';
	import { cx } from '#lib/format.js';
	import type { StatusCategory } from './types';

	/**
	 * Where the request is: received, being worked on, resolved, closed. Waiting on the client
	 * (or a supplier) is part of "In progress", said underneath.
	 */
	let { category, merged = false }: { category: StatusCategory; merged?: boolean } = $props();

	const steps = ['Received', 'In progress', 'Resolved', 'Closed'];
	const at = $derived(merged ? 3 : ({ new: 0, open: 1, waiting_client: 1, waiting_vendor: 1, resolved: 2, closed: 3 } as const)[category] ?? 0);
	const note = $derived(category === 'waiting_client' ? 'Waiting for your reply' : category === 'waiting_vendor' ? 'Waiting on a supplier' : '');
</script>

<ol class="flex items-start" aria-label="Progress">
	{#each steps as s, i (s)}
		{@const done = i < at}
		{@const current = i === at}
		<li class="relative flex min-w-0 flex-1 flex-col items-center text-center" aria-current={current ? 'step' : undefined}>
			{#if i > 0}
				<span class={cx('absolute top-3 right-1/2 h-0.5 w-full -translate-y-1/2', i <= at ? 'bg-accent' : 'bg-border')} aria-hidden="true"></span>
			{/if}
			<span
				class={cx(
					'relative z-10 inline-flex size-6 items-center justify-center rounded-full border-2 text-[0.6875rem] font-semibold',
					done ? 'border-accent bg-accent text-on-accent' : current ? 'border-accent bg-raised text-accent' : 'border-border bg-raised text-muted'
				)}
			>
				{#if done}<Check class="size-3.5" aria-hidden="true" />{:else}{i + 1}{/if}
			</span>
			<span class={cx('mt-1.5 text-xs', current ? 'text-fg font-medium' : 'text-muted')}>{s}<span class="sr-only">{done ? ' (done)' : current ? ' (now)' : ''}</span></span>
			{#if current && note}<span class="text-warning mt-0.5 text-[0.6875rem] font-medium">{note}</span>{/if}
		</li>
	{/each}
</ol>
