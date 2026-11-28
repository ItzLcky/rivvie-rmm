<script lang="ts">
	import { cx } from '#lib/format.js';
	import { hm } from '#lib/servicedesk/core.svelte.js';
	import type { TicketDetail } from '#lib/types.js';
	import Field from '#lib/ui/Field.svelte';
	import Select from '#lib/ui/Select.svelte';
	import TicketTime from '#lib/components/work/TicketTime.svelte';

	/** The Time & charges tab: time against the estimate, how it bills, and the time entries and products. */
	let { t, tech, onpatch }: { t: TicketDetail; tech: boolean; onpatch: (body: Record<string, unknown>, done?: string) => void } = $props();

	const editable = $derived(tech && !t.merged_into);
	const est = $derived(t.estimated_minutes ?? 0);
	const share = $derived(est ? Math.min(100, (t.minutes_logged / est) * 100) : 0);
	const over = $derived(est > 0 && t.minutes_logged > est);
</script>

<div class="space-y-4">
	<section class="card space-y-4 p-4" aria-labelledby="tc-h">
		<h2 id="tc-h" class="panel-title">Time and billing</h2>
		<div>
			<div class="mb-1.5 flex items-baseline justify-between text-sm">
				<span><span class="font-semibold tabular">{hm(t.minutes_logged)}</span> <span class="text-muted">logged</span></span>
				<span class="text-muted tabular">{est ? `of ${hm(est)} estimated` : 'No estimate'}</span>
			</div>
			{#if est}
				<div class="bg-sunken h-2 overflow-hidden rounded-full" role="progressbar" aria-label="Time logged against the estimate" aria-valuemin={0} aria-valuemax={est} aria-valuenow={t.minutes_logged}>
					<div class={cx('h-full rounded-full', over ? 'bg-danger' : share > 80 ? 'bg-warning-dot' : 'bg-accent')} style:width="{share}%"></div>
				</div>
				{#if over}<p class="text-danger mt-1 text-xs">{hm(t.minutes_logged - est)} over the estimate.</p>{/if}
			{/if}
		</div>
		{#if editable}
			<div class="grid gap-3 sm:grid-cols-2">
				<Field label="Contract" id="tc-contract" hint="The agreement its time bills against.">
					<Select
						id="tc-contract"
						class="w-full"
						value={t.contract_id ?? ''}
						disabled={!t.client_id}
						onchange={(e) => onpatch({ contract_id: e.currentTarget.value || null })}
						options={[{ value: '', label: 'Decide at approval' }, ...t.contracts.map((c) => ({ value: c.id, label: c.name }))]}
					/>
				</Field>
				<Field label="Billing" id="tc-billing">
					<Select
						id="tc-billing"
						class="w-full"
						value={t.billing}
						onchange={(e) => onpatch({ billing: e.currentTarget.value })}
						options={[{ value: 'default', label: 'As the work type says' }, { value: 'billable', label: 'Billable' }, { value: 'no_charge', label: 'No charge' }]}
					/>
				</Field>
			</div>
		{:else}
			<dl class="dl">
				<dt>Contract</dt><dd>{t.contract_name ?? 'Decided at approval'}</dd>
				<dt>Billing</dt><dd>{t.billing === 'billable' ? 'Billable' : t.billing === 'no_charge' ? 'No charge' : 'As the work type says'}</dd>
			</dl>
		{/if}
	</section>
	{#if tech}
		<TicketTime ticketId={t.id} clientId={t.client_id} locked={!!t.merged_into || t.status_category === 'closed'} number={t.number} subject={t.subject} />
	{/if}
</div>
