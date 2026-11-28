<script lang="ts">
	import { ChevronDown, CircleCheck, RotateCcw } from '@lucide/svelte';
	import { cx } from '#lib/format.js';
	import { categoryOf, DONE } from '#lib/servicedesk/tickets.svelte.js';
	import type { TicketDetail } from '#lib/types.js';
	import { dotClasses } from '#lib/ui/Badge.svelte';
	import { buttonBase, buttonVariants } from '#lib/ui/Button.svelte';
	import Menu, { type MenuItem } from '#lib/ui/Menu.svelte';

	/**
	 * The status as a split button: the main half takes the usual next step (resolve, or reopen
	 * a finished ticket), the arrow lists every status the ticket may move to. Allowed moves come
	 * from `t.allowed_status_ids` (board transitions, T3); without it every status is offered.
	 */
	let { t, onstatus }: { t: TicketDetail; onstatus: (statusId: string) => void } = $props();

	const allowed = $derived(t.statuses.filter((s) => s.id !== t.status_id && (!t.allowed_status_ids || t.allowed_status_ids.includes(s.id))));
	const done = $derived(DONE.includes(t.status_category));
	const quick = $derived(done ? allowed.find((s) => s.category === 'open') ?? allowed.find((s) => !DONE.includes(s.category)) : allowed.find((s) => s.category === 'resolved'));
	const cat = $derived(categoryOf(t.status_category));
	const items = $derived<MenuItem[]>([
		{ heading: `Now: ${t.status_name}` },
		...allowed.map((s) => ({ label: s.name, hint: categoryOf(s.category).label, onSelect: () => onstatus(s.id) })),
		...(allowed.length ? [] : [{ label: 'No other status allowed', disabled: true }])
	]);
</script>

<div class="inline-flex" role="group" aria-label="Status">
	<span class="border-border-strong bg-raised inline-flex h-9 items-center gap-2 rounded-l-md border border-r-0 px-3 text-sm font-medium" title={cat.label}>
		<span class={cx('size-2 rounded-full', dotClasses[cat.tone])} aria-hidden="true"></span>{t.status_name}
	</span>
	{#if quick}
		<button type="button" class={cx(buttonBase, buttonVariants.secondary, 'h-9 rounded-none border-[1.5px] px-3 text-sm [&_svg]:size-4')} onclick={() => onstatus(quick.id)}>
			{#if done}<RotateCcw />Reopen{:else}<CircleCheck />{quick.name}{/if}
		</button>
	{/if}
	<Menu {items} label="Change status">
		{#snippet trigger(props)}
			<button {...props} type="button" aria-label="Change status" class={cx(buttonBase, buttonVariants.secondary, 'h-9 w-8 rounded-l-none rounded-r-md border-[1.5px] px-0 [&_svg]:size-4', quick && '-ml-[1.5px]')}>
				<ChevronDown />
			</button>
		{/snippet}
	</Menu>
</div>
