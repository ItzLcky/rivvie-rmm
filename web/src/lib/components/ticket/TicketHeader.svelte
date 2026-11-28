<script lang="ts">
	import { Copy, GitMerge, MonitorSmartphone, UserCheck } from '@lucide/svelte';
	import { ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { session } from '#lib/session.svelte.js';
	import { toast } from '#lib/toast.svelte.js';
	import type { TicketDetail } from '#lib/types.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import Select from '#lib/ui/Select.svelte';
	import PriorityBadge from './PriorityBadge.svelte';
	import TicketStatus from './TicketStatus.svelte';

	/** The ticket page's title, crumbs, quick actions and the merged / triage banners. */
	let {
		t,
		tech,
		onpatch,
		onstatus,
		onmerge
	}: { t: TicketDetail; tech: boolean; onpatch: (body: Record<string, unknown>, done?: string) => void; onstatus: (statusId: string) => void; onmerge: () => void } = $props();
</script>

<PageHeader
	title={t.subject}
	crumbs={[{ label: 'Tickets', href: '/tickets' }, ...(t.client_id ? [{ label: t.client_name ?? '', href: `/clients/${t.client_id}?tab=tickets` }] : [{ label: 'Triage', href: '/tickets?view=triage' }]), { label: ticketNumber(t.number) }]}
	menu={[
		{ label: 'Copy ticket number', icon: Copy, onSelect: () => navigator.clipboard?.writeText(ticketNumber(t.number)).then(() => toast.success('Copied.')) },
		...(tech && !t.merged_into ? [{ label: 'Merge into another ticket…', icon: GitMerge, onSelect: () => onmerge() }] : [])
	]}
>
	{#snippet subtitle()}
		<span class="font-mono text-xs">{ticketNumber(t.number)}</span>
		<TicketStatus name={t.status_name} category={t.status_category} />
		<PriorityBadge priority={t.priority} long />
		{#if t.client_name}<span>{t.client_name}{#if t.contact_name}{' · '}{t.contact_name}{/if}</span>{:else}<Badge tone="warning">Triage</Badge>{/if}
		{#if t.source === 'agent'}<Badge icon={MonitorSmartphone} title="Asked for through the tray app on the linked device">From device</Badge>{/if}
	{/snippet}
	{#snippet actions()}
		{#if tech && !t.merged_into}
			{#if t.assignee_id !== session.user?.id}<Button icon={UserCheck} onclick={() => onpatch({ assignee_id: session.user!.id }, 'Assigned to you.')}>Assign to me</Button>{/if}
			<Select aria-label="Status" class="w-44" value={t.status_id} onchange={(e) => onstatus(e.currentTarget.value)} options={t.statuses.map((s) => ({ value: s.id, label: s.name }))} />
		{/if}
	{/snippet}
</PageHeader>

{#if t.merged_into}
	<p class="border-border bg-sunken mb-4 rounded-md border px-3 py-2 text-sm">
		Merged into <a class="link" href="/tickets/{t.merged_into}">{ticketNumber(t.merged_into_number ?? 0)}</a>; its history continues there.
	</p>
{:else if !t.client_id}
	<p class="border-warning/40 bg-warning-soft text-warning mb-4 rounded-md border px-3 py-2 text-sm">
		From an unknown sender ({t.requester_email || 'no address'}). Choose a client to file it; add them as a contact so their next mail is filed automatically.
	</p>
{/if}
