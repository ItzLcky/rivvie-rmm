<script lang="ts">
	import { datetime } from '#lib/format.js';
	import { hm } from '#lib/servicedesk/core.svelte.js';
	import { priorityOf, ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import type { TicketDetail, TicketEvent } from '#lib/types.js';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Segmented from '#lib/ui/Segmented.svelte';

	/** Every change, rule, SLA and link event as an audit table, newest first, with filters. */
	let { t }: { t: TicketDetail } = $props();

	type Filter = 'all' | 'changes' | 'automation' | 'links' | 'work';
	let filter = $state<Filter>('all');
	const groups: Record<Exclude<Filter, 'all'>, string[]> = {
		changes: ['change'],
		automation: ['rule', 'sla', 'reminder', 'alert', 'approval', 'csat'],
		links: ['link', 'agent', 'doc', 'merge', 'split'],
		work: ['time', 'job', 'session', 'call']
	};
	const all = $derived([...t.events].filter((e) => Object.values(groups).some((g) => g.includes(e.kind))).reverse());
	const rows = $derived(filter === 'all' ? all : all.filter((e) => groups[filter as Exclude<Filter, 'all'>].includes(e.kind)));

	const show = (field: string, v: unknown): string => {
		if (v === null || v === undefined || v === '' || (Array.isArray(v) && !v.length)) return 'none';
		if (Array.isArray(v)) return v.join(', ');
		if (field === 'priority') return priorityOf(v as 1).short;
		if (field === 'due' || field === 'follow_up') return datetime(String(v));
		if (field === 'estimate') return hm(Number(v));
		if (field === 'parent') return ticketNumber(Number(v));
		if (typeof v === 'boolean') return v ? 'yes' : 'no';
		return String(v);
	};
	const kindNames: Record<string, string> = {
		change: 'Change', rule: 'Rule', sla: 'SLA', reminder: 'Reminder', alert: 'Alert', approval: 'Approval', csat: 'Survey', link: 'Link',
		agent: 'Agent', doc: 'Page', merge: 'Merge', split: 'Split', time: 'Time', job: 'Script', session: 'Session', call: 'Call'
	};
	function what(e: TicketEvent): { field: string; text: string } {
		const d = e.data as Record<string, unknown>;
		if (e.kind === 'change') {
			const f = String(d.field ?? '');
			return { field: f.replaceAll('_', ' '), text: `${show(f, d.from)} → ${show(f, d.to)}` };
		}
		if (e.kind === 'agent') return { field: 'agent', text: `${d.linked ? 'Linked' : 'Unlinked'} ${d.hostname ?? 'an agent'}` };
		if (e.kind === 'doc') return { field: 'page', text: `${d.linked ? 'Linked' : 'Unlinked'} ${d.title ?? 'a page'}` };
		if (e.kind === 'merge') return { field: 'merge', text: d.into ? `Merged into ${ticketNumber(Number(d.into_number))}` : `Merged in ${ticketNumber(Number(d.from_number))}` };
		if (e.kind === 'split') return { field: 'split', text: d.to ? `Split off ${ticketNumber(Number(d.to_number))}` : `Split from ${ticketNumber(Number(d.from_number))}` };
		if (e.kind === 'time') return { field: 'time', text: `${hm(Number(d.minutes ?? 0))}${d.work_type ? ` of ${d.work_type}` : ''}` };
		if (e.kind === 'job') return { field: 'script', text: `${d.script ?? 'Ad-hoc script'} on ${d.hostname ?? 'an agent'}: ${d.status}` };
		if (e.kind === 'alert') return { field: 'alert', text: e.body.split('\n')[0] || String(d.state ?? 'alert') };
		return { field: kindNames[e.kind]?.toLowerCase() ?? e.kind, text: e.body.split('\n')[0] || '–' };
	}
</script>

<div class="space-y-3">
	<Segmented
		label="Show"
		value={filter}
		onchange={(v) => (filter = v)}
		options={[
			{ value: 'all', label: 'All' },
			{ value: 'changes', label: 'Changes' },
			{ value: 'automation', label: 'Automation' },
			{ value: 'links', label: 'Links' },
			{ value: 'work', label: 'Work' }
		]}
	/>
	{#if rows.length}
		<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
		<div class="card overflow-x-auto" role="region" aria-label="Activity" tabindex="0">
			<table class="table">
				<caption class="sr-only">Activity on {ticketNumber(t.number)}</caption>
				<thead><tr><th scope="col">When</th><th scope="col">Who</th><th scope="col">What</th><th scope="col">Change</th></tr></thead>
				<tbody>
					{#each rows as e (e.id)}
						{@const w = what(e)}
						<tr>
							<td class="text-muted text-xs whitespace-nowrap tabular"><time datetime={e.created_at}>{datetime(e.created_at)}</time></td>
							<td class="text-sm whitespace-nowrap">{e.author_name}</td>
							<td class="text-muted text-xs whitespace-nowrap">{kindNames[e.kind] ?? e.kind}{#if e.kind === 'change'}: {w.field}{/if}</td>
							<td class="min-w-48 text-sm break-words">{w.text}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	{:else}
		<EmptyState compact title="Nothing here yet" />
	{/if}
</div>
