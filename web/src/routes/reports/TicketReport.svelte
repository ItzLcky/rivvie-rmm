<script lang="ts">
	import { Download, FileDown } from '@lucide/svelte';
	import { api, qs } from '#lib/api.js';
	import { num } from '#lib/format.js';
	import { resource } from '#lib/resource.svelte.js';
	import type { TicketAnalysis, TicketBreakdownRow } from '#lib/servicedesk/types.js';
	import { fmtMinutes } from '#lib/work/time.js';
	import Async from '#lib/ui/Async.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Stat from '#lib/ui/Stat.svelte';
	import HBars from '#lib/components/work/HBars.svelte';
	import Kpi from './Kpi.svelte';

	/** Ticket analysis (T5): ageing, categories and types, reopens, first-contact resolution, percentiles, technicians, top contacts and devices. */
	let { from, to, clientId }: { from: string; to: string; clientId: string } = $props();
	const report = resource(() => api.get<TicketAnalysis>(`/reports/tickets${qs({ from, to, client_id: clientId })}`));
	const csv = (table: string) => `/api/reports/tickets${qs({ from, to, client_id: clientId, format: 'csv', table })}`;
	const pdf = $derived(`/api/reports/tickets${qs({ from, to, client_id: clientId, format: 'pdf' })}`);
	const m = (v: number | null) => (v == null ? '–' : fmtMinutes(v));
	const p = (n: number, of: number) => (of ? `${Math.round((n * 1000) / of) / 10}%` : '–');
	const pctText = (v: number | null) => (v == null ? '–' : `${v}%`);
	const top = (rows: TicketBreakdownRow[]) => Math.max(1, ...rows.map((r) => Math.max(r.opened, r.resolved)));
</script>

{#snippet head(title: string, id: string, table: string)}
	<header class="panel-head">
		<h3 id={id} class="panel-title">{title}</h3>
		<Button size="xs" variant="ghost" icon={Download} href={csv(table)} download>CSV<span class="sr-only"> of {title.toLowerCase()}</span></Button>
	</header>
{/snippet}

{#snippet breakdown(rows: TicketBreakdownRow[], col: string, label: string)}
	{#if !rows.length}
		<p class="text-muted px-4 py-3 text-sm">No tickets in this period.</p>
	{:else}
		<div class="max-h-96 overflow-auto">
			<table class="table">
				<caption class="sr-only">Tickets {label}</caption>
				<thead><tr><th>{col}</th><th class="text-right">Opened</th><th class="text-right">Resolved</th><th class="text-right">Reopened</th><th class="text-right">Median resolution</th><th class="hidden w-28 sm:table-cell"><span class="sr-only">Chart</span></th></tr></thead>
				<tbody>
					{#each rows as b (b.name)}
						<tr>
							<td class="max-w-56 truncate" title={b.name}>{b.name}</td>
							<td class="text-right tabular">{num(b.opened)}</td>
							<td class="text-right tabular">{num(b.resolved)}</td>
							<td class="text-right tabular">{b.reopened || '–'}</td>
							<td class="text-right tabular">{m(b.median_resolution_mins)}</td>
							<td class="hidden sm:table-cell" aria-hidden="true">
								<div class="h-1.5 rounded-full" style="width: {(b.opened / top(rows)) * 100}%; background: var(--chart-1)"></div>
								<div class="mt-0.5 h-1.5 rounded-full" style="width: {(b.resolved / top(rows)) * 100}%; background: var(--chart-2)"></div>
							</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	{/if}
{/snippet}

<Async res={report}>
	{#snippet children(r)}
		<h2 class="sr-only">Ticket analysis</h2>
		<div class="mb-3 flex justify-end"><Button size="sm" icon={FileDown} href={pdf} download>PDF</Button></div>
		<div class="grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-6">
			<Stat label="Opened" value={r.opened} />
			<Stat label="Resolved" value={r.resolved} />
			<Kpi label="Reopen rate" value={pctText(r.reopen.pct)} tone={r.reopen.pct != null && r.reopen.pct > 10 ? 'warning' : undefined} note="{num(r.reopen.reopened)} of {num(r.reopen.resolved)} resolved" />
			<Kpi label="First-contact resolution" value={pctText(r.fcr.pct)} note="{num(r.fcr.count)} of {num(r.fcr.eligible)}: one reply at most, not reopened" />
			<Kpi label="First response, median" value={m(r.first_response_mins.p50)} note="90% within {m(r.first_response_mins.p90)}" />
			<Kpi label="Resolution, median" value={m(r.resolution_mins.p50)} note="90% within {m(r.resolution_mins.p90)}" />
		</div>

		<div class="mt-5 grid grid-cols-[minmax(0,1fr)] gap-5 lg:grid-cols-2">
			<section class="card p-4" aria-labelledby="pct-h">
				<h3 id="pct-h" class="panel-title mb-3">Response and resolution times</h3>
				<table class="table">
					<caption class="sr-only">Percentiles of first response and resolution time</caption>
					<thead><tr><th></th><th class="text-right">Median</th><th class="text-right">75%</th><th class="text-right">90%</th></tr></thead>
					<tbody>
						{#each [{ l: 'First response', v: r.first_response_mins }, { l: 'Resolution', v: r.resolution_mins }] as x (x.l)}
							<tr><td>{x.l}</td><td class="text-right tabular">{m(x.v.p50)}</td><td class="text-right tabular">{m(x.v.p75)}</td><td class="text-right tabular">{m(x.v.p90)}</td></tr>
						{/each}
					</tbody>
				</table>
				<p class="text-muted mt-2 text-xs">75% and 90%: that share of tickets got there within the time shown.</p>
			</section>
			<section class="card" aria-labelledby="ageing-h">
				{@render head('Open tickets by age', 'ageing-h', 'ageing')}
				{#if r.ageing.length}
					<div class="p-4">
						<HBars
							label="Open tickets by age"
							tone="warning"
							items={[
								{ label: 'Under a day', value: r.ageing.reduce((n, b) => n + b.under_1d, 0) },
								{ label: '1–3 days', value: r.ageing.reduce((n, b) => n + b['1_3d'], 0) },
								{ label: '3–7 days', value: r.ageing.reduce((n, b) => n + b['3_7d'], 0) },
								{ label: '7–30 days', value: r.ageing.reduce((n, b) => n + b['7_30d'], 0) },
								{ label: 'Over 30 days', value: r.ageing.reduce((n, b) => n + b.over_30d, 0) }
							]}
						/>
					</div>
					<div class="overflow-x-auto border-t border-border">
						<table class="table">
							<caption class="sr-only">Open tickets by board and age</caption>
							<thead><tr><th>Board</th><th class="text-right">Open</th><th class="text-right">&lt; 1 d</th><th class="text-right">1–3 d</th><th class="text-right">3–7 d</th><th class="text-right">7–30 d</th><th class="text-right">&gt; 30 d</th></tr></thead>
							<tbody>
								{#each r.ageing as b (b.name)}
									<tr><td class="max-w-40 truncate">{b.name}</td><td class="text-right tabular">{b.open}</td><td class="text-right tabular">{b.under_1d}</td><td class="text-right tabular">{b['1_3d']}</td><td class="text-right tabular">{b['3_7d']}</td><td class="text-right tabular">{b['7_30d']}</td><td class="text-right tabular">{b.over_30d}</td></tr>
								{/each}
							</tbody>
						</table>
					</div>
				{:else}<p class="text-muted px-4 py-3 text-sm">Nothing open.</p>{/if}
			</section>
		</div>

		<div class="mt-5 grid grid-cols-[minmax(0,1fr)] gap-5 lg:grid-cols-2">
			<section class="card" aria-labelledby="cat-h">{@render head('By category', 'cat-h', 'categories')}{@render breakdown(r.by_category, 'Category', 'by category')}</section>
			<section class="card" aria-labelledby="type-h">{@render head('By type', 'type-h', 'types')}{@render breakdown(r.by_type, 'Type', 'by type')}</section>
		</div>
		<p class="text-muted mt-2 flex flex-wrap gap-4 text-xs" aria-hidden="true">
			<span class="inline-flex items-center gap-1.5"><span class="size-2.5 rounded-sm" style="background: var(--chart-1)"></span>Opened</span>
			<span class="inline-flex items-center gap-1.5"><span class="size-2.5 rounded-sm" style="background: var(--chart-2)"></span>Resolved</span>
		</p>

		<section class="card mt-5" aria-labelledby="techs-h">
			{@render head('Technician performance', 'techs-h', 'technicians')}
			{#if r.technicians.length}
				<div class="overflow-x-auto">
					<table class="table">
						<caption class="sr-only">Technician performance</caption>
						<thead>
							<tr>
								<th>Technician</th><th class="text-right">Opened</th><th class="text-right">Resolved</th><th class="text-right">Open now</th>
								<th class="text-right">First response</th><th class="text-right">Resolution</th><th class="text-right">First contact</th>
								<th class="text-right">Reopened</th><th class="text-right">In SLA</th><th class="text-right">Satisfaction</th><th class="text-right">Hours</th>
							</tr>
						</thead>
						<tbody>
							{#each r.technicians as x (x.name)}
								<tr>
									<td class="max-w-48 truncate">{x.name}</td>
									<td class="text-right tabular">{num(x.opened)}</td>
									<td class="text-right tabular">{num(x.resolved)}</td>
									<td class="text-right tabular">{num(x.open_now)}</td>
									<td class="text-right tabular">{m(x.median_first_response_mins)}</td>
									<td class="text-right tabular">{m(x.median_resolution_mins)}</td>
									<td class="text-right tabular">{p(x.fcr, x.fcr_eligible)}</td>
									<td class="text-right tabular">{p(x.reopened, x.resolved)}</td>
									<td class="text-right tabular">{p(x.sla_met, x.sla_total)}</td>
									<td class="text-right tabular">{p(x.csat_good, x.csat_good + x.csat_bad)}</td>
									<td class="text-right tabular">{(x.minutes_logged / 60).toFixed(1)}</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
				<p class="text-muted border-border border-t px-4 py-2 text-xs">Times are medians. Tickets count for their owner.</p>
			{:else}<p class="text-muted px-4 py-3 text-sm">No tickets with an owner in this period.</p>{/if}
		</section>

		<div class="mt-5 grid grid-cols-[minmax(0,1fr)] gap-5 lg:grid-cols-2">
			<section class="card" aria-labelledby="contacts-h">
				{@render head('Contacts with the most tickets', 'contacts-h', 'contacts')}
				{#if r.top_contacts.length}
					<table class="table">
						<caption class="sr-only">Contacts with the most tickets opened in the period</caption>
						<thead><tr><th>Contact</th><th>Client</th><th class="text-right">Tickets</th><th class="text-right">Open now</th></tr></thead>
						<tbody>{#each r.top_contacts as c, i (i)}<tr><td class="max-w-40 truncate">{c.name}</td><td class="text-muted max-w-40 truncate">{c.client_name}</td><td class="text-right tabular">{c.tickets}</td><td class="text-right tabular">{c.open_now || '–'}</td></tr>{/each}</tbody>
					</table>
				{:else}<p class="text-muted px-4 py-3 text-sm">No tickets from contacts in this period.</p>{/if}
			</section>
			<section class="card" aria-labelledby="devices-h">
				{@render head('Devices with the most tickets', 'devices-h', 'devices')}
				{#if r.top_devices.length}
					<table class="table">
						<caption class="sr-only">Devices linked to the most tickets opened in the period</caption>
						<thead><tr><th>Device</th><th>Client</th><th class="text-right">Tickets</th></tr></thead>
						<tbody>{#each r.top_devices as d, i (i)}<tr><td class="max-w-40 truncate">{d.hostname}</td><td class="text-muted max-w-40 truncate">{d.client_name}</td><td class="text-right tabular">{d.tickets}</td></tr>{/each}</tbody>
					</table>
				{:else}<p class="text-muted px-4 py-3 text-sm">No devices linked to tickets in this period.</p>{/if}
			</section>
		</div>
	{/snippet}
</Async>
