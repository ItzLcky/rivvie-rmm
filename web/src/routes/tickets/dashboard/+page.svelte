<script lang="ts">
	import { CalendarClock, Clock, Expand, Hourglass, Minimize2, Timer, UserX } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { ago, cx, datetime, num } from '#lib/format.js';
	import { resource } from '#lib/resource.svelte.js';
	import { clientId, currentClient, withClient } from '#lib/scope.svelte.js';
	import { ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import type { DeskDashboard } from '#lib/servicedesk/types.js';
	import { param, qs, setParams } from '#lib/url.svelte.js';
	import Async from '#lib/ui/Async.svelte';
	import Button from '#lib/ui/Button.svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import Segmented from '#lib/ui/Segmented.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import Stat from '#lib/ui/Stat.svelte';
	import HBars from '#lib/components/work/HBars.svelte';
	import DailyChart from '#lib/components/ticket/DailyChart.svelte';

	/**
	 * The service desk at a glance: the open queue, what came in and went out each day, ageing,
	 * SLA attainment, everyone's load and what waits on clients. `?wall=1` is the wallboard: no
	 * app chrome, larger type, refreshed every minute.
	 */
	const wall = $derived(param('wall') === '1');
	const days = $derived(['7', '14', '30'].includes(param('days')) ? param('days') : '14');
	const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
	const res = resource(() => api.get<DeskDashboard>(`/tickets/dashboard${qs({ client_id: clientId(), days, tz })}`));
	$effect(() => {
		const timer = setInterval(() => res.reload(), wall ? 60_000 : 120_000);
		return () => clearInterval(timer);
	});
	const scoped = $derived(currentClient());
	const list = (q: string) => withClient(`/tickets${q}`);
	const pctText = (p: number | null) => (p == null ? '–' : `${p}%`);
	const pctTone = (p: number | null) => (p == null ? '' : p >= 95 ? 'text-success' : p >= 80 ? 'text-warning' : 'text-danger');
	const statusLabels: Record<string, string> = { new: 'New', open: 'Open', waiting_client: 'Waiting on client', waiting_vendor: 'Waiting on vendor' };
	const topLoad = (d: DeskDashboard) => Math.max(1, ...d.technicians.map((x) => x.open));
</script>

<svelte:head><title>Service desk dashboard</title></svelte:head>

<div class={cx(wall && 'wallboard min-h-dvh p-4 sm:p-6')}>
	{#if wall}
		<div class="mb-4 flex flex-wrap items-center gap-3">
			<h1 class="text-2xl font-semibold tracking-tight">{scoped ? `${scoped.name}: service desk` : 'Service desk'}</h1>
			{#if res.data}<span class="text-muted text-sm">Updated <time datetime={res.data.generated_at}>{new Date(res.data.generated_at).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })}</time></span>{/if}
			<Button class="ml-auto print:hidden" size="sm" variant="ghost" icon={Minimize2} onclick={() => setParams({ wall: null })}>Leave wallboard</Button>
		</div>
	{:else}
		<PageHeader title="Service desk dashboard" description={scoped ? `The queue for ${scoped.name}.` : 'The open queue, the last days, and who has what.'}>
			{#snippet actions()}
				<Segmented label="Days shown" value={days} options={[{ value: '7', label: '7 days' }, { value: '14', label: '14 days' }, { value: '30', label: '30 days' }]} onchange={(v) => setParams({ days: v === '14' ? null : v })} />
				<Button icon={Expand} onclick={() => setParams({ wall: '1' })}>Wallboard</Button>
			{/snippet}
		</PageHeader>
	{/if}

	<Async {res}>
		{#snippet skeleton()}
			<div class="grid grid-cols-2 gap-3 md:grid-cols-5">{#each Array(5) as _, i (i)}<div class="card p-4"><Skeleton lines={2} /></div>{/each}</div>
			<div class="mt-4 grid gap-4 lg:grid-cols-2"><div class="card p-4"><Skeleton lines={6} /></div><div class="card p-4"><Skeleton lines={6} /></div></div>
		{/snippet}
		{#snippet children(d)}
			<section aria-label="Open queue" class="grid grid-cols-2 gap-3 md:grid-cols-5">
				<Stat label="Open" icon={Clock} value={d.open} href={list('?view=open')} />
				<Stat label="Unassigned" icon={UserX} value={d.unassigned} tone="warning" href={list('?view=unassigned')} />
				<Stat label="Breaching SLA" icon={Timer} value={d.breaching} tone="danger" href={list('?view=breached')} />
				<Stat label="Due today" icon={CalendarClock} value={d.due_today} tone="warning" href={list('?view=due_soon')} />
				<Stat label="Waiting on client" icon={Hourglass} value={d.waiting_client} href={list('?view=waiting')} />
			</section>

			<div class="mt-4 grid grid-cols-[minmax(0,1fr)] items-start gap-4 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
				<section class="card p-4" aria-labelledby="daily-h">
					<h2 id="daily-h" class="panel-title mb-3">Opened and resolved, last {d.daily.length} days</h2>
					<DailyChart days={d.daily} height={wall ? 200 : 160} />
				</section>
				<section class="card p-4" aria-labelledby="sla-h">
					<h2 id="sla-h" class="panel-title mb-3">Last 30 days</h2>
					<div class="grid grid-cols-3 gap-3">
						{#each [{ l: 'First response in SLA', a: d.sla.respond }, { l: 'Resolved in SLA', a: d.sla.resolve }] as x (x.l)}
							<div class="min-w-0">
								<div class="text-muted text-xs font-medium">{x.l}</div>
								<div class={cx('mt-1 text-2xl font-semibold tabular', pctTone(x.a.pct))}>{pctText(x.a.pct)}</div>
								<div class="text-muted text-xs">{num(x.a.met)} of {num(x.a.total)}</div>
								<div class="bg-sunken mt-2 h-2 overflow-hidden rounded-full" aria-hidden="true"><div class="bg-success h-full rounded-full" style="width: {x.a.pct ?? 0}%"></div></div>
							</div>
						{/each}
						<div class="min-w-0">
							<div class="text-muted text-xs font-medium">Satisfaction</div>
							<div class={cx('mt-1 text-2xl font-semibold tabular', pctTone(d.csat.pct))}>{pctText(d.csat.pct)}</div>
							<div class="text-muted text-xs">{d.csat.good + d.csat.bad ? `${num(d.csat.good)} good · ${num(d.csat.bad)} bad` : 'No answers'}</div>
						</div>
					</div>
				</section>
			</div>

			<div class="mt-4 grid grid-cols-[minmax(0,1fr)] items-start gap-4 lg:grid-cols-3">
				<section class="card p-4" aria-labelledby="status-h">
					<h2 id="status-h" class="panel-title mb-3">Open by status</h2>
					{#if d.by_status.length}
						<HBars label="Open tickets by status" items={d.by_status.map((s) => ({ label: s.name === statusLabels[s.category] ? s.name : `${s.name}`, value: s.count, text: num(s.count) }))} />
					{:else}<p class="text-muted text-sm">Nothing open.</p>{/if}
				</section>
				<section class="card p-4" aria-labelledby="age-h">
					<h2 id="age-h" class="panel-title mb-3">Open by age</h2>
					<HBars
						label="Open tickets by age"
						tone="warning"
						items={[
							{ label: 'Under a day', value: d.ageing.under_1d },
							{ label: '1–3 days', value: d.ageing['1_3d'] },
							{ label: '3–7 days', value: d.ageing['3_7d'] },
							{ label: '7–30 days', value: d.ageing['7_30d'] },
							{ label: 'Over 30 days', value: d.ageing.over_30d }
						]}
					/>
				</section>
				<section class="card" aria-labelledby="waiting-h">
					<header class="panel-head"><h2 id="waiting-h" class="panel-title">Waiting on the client longest</h2></header>
					{#if d.waiting.length}
						<ul class="divide-border divide-y">
							{#each d.waiting as w (w.id)}
								<li>
									<a href="/tickets/{w.id}" class="hover:bg-hover/60 flex items-center gap-2 px-4 py-2 text-sm">
										<span class="text-muted font-mono text-xs">{ticketNumber(w.number)}</span>
										<span class="min-w-0 flex-1 truncate">{w.subject}{#if w.client_name}<span class="text-muted">{` · ${w.client_name}`}</span>{/if}</span>
										<time class="text-muted shrink-0 text-xs tabular" datetime={w.since} title={datetime(w.since)}>{ago(w.since)}</time>
									</a>
								</li>
							{/each}
						</ul>
					{:else}<p class="text-muted px-4 py-3 text-sm">Nothing is waiting on a client.</p>{/if}
				</section>
			</div>

			<div class="mt-4 grid grid-cols-[minmax(0,1fr)] items-start gap-4 lg:grid-cols-2">
				<section class="card" aria-labelledby="tech-h">
					<header class="panel-head"><h2 id="tech-h" class="panel-title">Workload</h2></header>
					{#if d.technicians.length}
						<div class="overflow-x-auto">
							<table class="table">
								<caption class="sr-only">Open tickets per technician</caption>
								<thead><tr><th>Technician</th><th class="text-right">Open</th><th class="text-right">Due today</th><th class="text-right">Breaching</th><th class="hidden w-32 sm:table-cell"><span class="sr-only">Chart</span></th></tr></thead>
								<tbody>
									{#each d.technicians as x (x.id)}
										<tr>
											<td class="max-w-48 truncate">{x.name}</td>
											<td class="text-right tabular">{num(x.open)}</td>
											<td class={cx('text-right tabular', x.due_today > 0 && 'text-warning font-medium')}>{x.due_today || '–'}</td>
											<td class={cx('text-right tabular', x.breaching > 0 && 'text-danger font-medium')}>{x.breaching || '–'}</td>
											<td class="hidden sm:table-cell" aria-hidden="true"><div class="bg-accent h-1.5 rounded-full" style="width: {(x.open / topLoad(d)) * 100}%"></div></td>
										</tr>
									{/each}
								</tbody>
							</table>
						</div>
					{:else}<p class="text-muted px-4 py-3 text-sm">No open tickets have an owner.</p>{/if}
				</section>
				<section class="card" aria-labelledby="boards-h">
					<header class="panel-head"><h2 id="boards-h" class="panel-title">By board</h2></header>
					{#if d.by_board.length}
						<div class="overflow-x-auto">
							<table class="table">
								<caption class="sr-only">Open tickets per board</caption>
								<thead><tr><th>Board</th><th class="text-right">Open</th><th class="text-right">Unassigned</th><th class="text-right">Breaching</th></tr></thead>
								<tbody>
									{#each d.by_board as b (b.id)}
										<tr>
											<td class="max-w-48 truncate"><a class="hover:text-accent" href={list(`?board_id=${b.id}`)}>{b.name}</a></td>
											<td class="text-right tabular">{num(b.open)}</td>
											<td class={cx('text-right tabular', b.unassigned > 0 && 'text-warning font-medium')}>{b.unassigned || '–'}</td>
											<td class={cx('text-right tabular', b.breaching > 0 && 'text-danger font-medium')}>{b.breaching || '–'}</td>
										</tr>
									{/each}
								</tbody>
							</table>
						</div>
					{:else}<p class="text-muted px-4 py-3 text-sm">Nothing open.</p>{/if}
				</section>
			</div>
		{/snippet}
	</Async>
</div>

<style>
	/* The wallboard is read from across the room. */
	.wallboard {
		background: var(--surface);
		font-size: 1.0625rem;
	}
</style>
