<script lang="ts">
	import { num } from '#lib/format.js';
	import { dayLabel } from '#lib/work/time.js';

	/**
	 * Tickets opened against resolved, a pair of columns per day. Each day is one hover and
	 * focus target with both figures; the same figures are in a table for screen readers.
	 */
	let { days, height = 160 }: { days: { day: string; opened: number; resolved: number }[]; height?: number } = $props();

	const W = 640;
	const pad = { top: 12, bottom: 22, left: 28, right: 4 };
	const max = $derived(Math.max(1, ...days.map((d) => Math.max(d.opened, d.resolved))));
	const top = $derived(niceMax(max));
	const slot = $derived((W - pad.left - pad.right) / Math.max(1, days.length));
	const bar = $derived(Math.max(2, Math.min(14, (slot - 6) / 2 - 1)));
	const plotH = $derived(height - pad.top - pad.bottom);
	const y = (v: number) => pad.top + plotH - (v / top) * plotH;
	function niceMax(m: number) {
		const step = m <= 5 ? 1 : m <= 10 ? 2 : m <= 25 ? 5 : m <= 50 ? 10 : Math.pow(10, Math.floor(Math.log10(m))) / 2;
		return Math.ceil(m / step) * step;
	}
	const ticks = $derived([0, top / 2, top]);
	const labelEvery = $derived(Math.ceil(days.length / 10));
	let hover = $state<number | null>(null);
	const short = (d: string) => dayLabel(d, { day: 'numeric', month: 'short' });
</script>

<div class="relative">
	<div class="text-muted mb-2 flex flex-wrap items-center gap-4 text-xs" aria-hidden="true">
		<span class="inline-flex items-center gap-1.5"><span class="size-2.5 rounded-sm" style="background: var(--chart-1)"></span>Opened</span>
		<span class="inline-flex items-center gap-1.5"><span class="size-2.5 rounded-sm" style="background: var(--chart-2)"></span>Resolved</span>
	</div>
	<svg viewBox="0 0 {W} {height}" class="block h-auto w-full" role="img" aria-label="Tickets opened and resolved per day" onmouseleave={() => (hover = null)}>
		{#each ticks as t (t)}
			<line x1={pad.left} x2={W - pad.right} y1={y(t)} y2={y(t)} stroke="var(--chart-grid)" />
			<text x={pad.left - 6} y={y(t) + 3} text-anchor="end" font-size="10" fill="var(--muted)">{num(t)}</text>
		{/each}
		{#each days as d, i (d.day)}
			{@const x = pad.left + i * slot + slot / 2}
			{#if hover === i}<rect x={x - slot / 2} y={pad.top} width={slot} height={plotH} fill="var(--hover)" opacity="0.6" />{/if}
			{#if d.opened}<path d={col(x - bar - 1, y(d.opened), bar, plotH + pad.top - y(d.opened))} fill="var(--chart-1)" />{/if}
			{#if d.resolved}<path d={col(x + 1, y(d.resolved), bar, plotH + pad.top - y(d.resolved))} fill="var(--chart-2)" />{/if}
			{#if i % labelEvery === 0 || i === days.length - 1}
				<text {x} y={height - 6} text-anchor="middle" font-size="10" fill="var(--muted)">{short(d.day)}</text>
			{/if}
			<!-- The hover target is the whole day, taller and wider than its columns. -->
			<rect
				x={x - slot / 2}
				y={pad.top}
				width={slot}
				height={plotH}
				fill="transparent"
				role="presentation"
				onmouseenter={() => (hover = i)}
			/>
		{/each}
	</svg>
	{#if hover !== null && days[hover]}
		{@const d = days[hover]}
		<div
			class="bg-raised border-border shadow-pop pointer-events-none absolute top-6 z-10 rounded-md border px-2.5 py-1.5 text-xs"
			style="left: clamp(0px, calc({((pad.left + hover * slot + slot / 2) / W) * 100}% - 4rem), calc(100% - 8rem))"
		>
			<div class="font-medium">{dayLabel(d.day, { weekday: 'short', day: 'numeric', month: 'short' })}</div>
			<div class="text-muted">Opened <span class="text-fg tabular font-medium">{num(d.opened)}</span> · Resolved <span class="text-fg tabular font-medium">{num(d.resolved)}</span></div>
		</div>
	{/if}
	<table class="sr-only">
		<caption>Tickets opened and resolved per day</caption>
		<thead><tr><th>Day</th><th>Opened</th><th>Resolved</th></tr></thead>
		<tbody>{#each days as d (d.day)}<tr><td>{dayLabel(d.day, { day: 'numeric', month: 'long' })}</td><td>{d.opened}</td><td>{d.resolved}</td></tr>{/each}</tbody>
	</table>
</div>

<script lang="ts" module>
	/** A column with its top corners rounded (4px, less for thin ones), standing on the baseline. */
	function col(x: number, y: number, w: number, h: number): string {
		const r = Math.min(4, w / 2, h);
		return `M${x},${y + h}V${y + r}Q${x},${y} ${x + r},${y}H${x + w - r}Q${x + w},${y} ${x + w},${y + r}V${y + h}Z`;
	}
</script>
