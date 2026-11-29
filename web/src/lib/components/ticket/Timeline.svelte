<script lang="ts">
	import { ArrowRightLeft, ChevronDown, ChevronRight, Pin } from '@lucide/svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { api } from '#lib/api.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { toast } from '#lib/toast.svelte.js';
	import type { Ticket, TicketDetail, TicketEvent } from '#lib/types.js';
	import Segmented from '#lib/ui/Segmented.svelte';
	import TimelineEvent from './TimelineEvent.svelte';

	/**
	 * The ticket's timeline, oldest first: pinned entries on top, a filter (everything, the
	 * conversation with the client, internal entries, system events), and runs of field changes
	 * folded into one line. `#event-<id>` in the address scrolls to an entry.
	 */
	let { t, tech }: { t: TicketDetail; tech: boolean } = $props();

	type Filter = 'all' | 'conversation' | 'internal' | 'system';
	let filter = $state<Filter>('all');

	const conversational = (k: string) => k === 'created' || k === 'reply' || k === 'message' || k === 'note' || k === 'resolution' || k === 'forward';
	const internal = (e: TicketEvent) => e.kind === 'note' || e.kind === 'forward' || ((e.kind === 'message' || e.kind === 'resolution') && !e.public);
	function matches(e: TicketEvent, f: Filter): boolean {
		if (f === 'all') return true;
		if (f === 'system') return !conversational(e.kind);
		if (f === 'internal') return conversational(e.kind) && internal(e);
		return conversational(e.kind) && !internal(e);
	}
	const counts = $derived({
		conversation: t.events.filter((e) => matches(e, 'conversation')).length,
		internal: t.events.filter((e) => matches(e, 'internal')).length,
		system: t.events.filter((e) => matches(e, 'system')).length
	});
	const pinned = $derived(t.events.filter((e) => e.data.pinned === true));

	// Three or more field changes in a row fold into one line until opened.
	type Row = { kind: 'event'; e: TicketEvent } | { kind: 'changes'; key: string; events: TicketEvent[] };
	const rows = $derived.by(() => {
		const out: Row[] = [];
		let run: TicketEvent[] = [];
		const flush = () => {
			if (run.length >= 3) out.push({ kind: 'changes', key: `c-${run[0].id}`, events: run });
			else for (const e of run) out.push({ kind: 'event', e });
			run = [];
		};
		for (const e of t.events) {
			if (!matches(e, filter)) continue;
			if (e.kind === 'change') {
				run.push(e);
				continue;
			}
			flush();
			out.push({ kind: 'event', e });
		}
		flush();
		return out;
	});
	let opened = $state<Record<string, boolean>>({});

	// Jump to `#event-<id>` once the entries are there (the run it's in opens).
	let jumped = '';
	$effect(() => {
		const hash = page.url.hash;
		if (!hash.startsWith('#event-') || hash === jumped || !t.events.length) return;
		jumped = hash;
		const id = Number(hash.slice(7));
		const run = rows.find((r) => r.kind === 'changes' && r.events.some((e) => e.id === id));
		if (run && run.kind === 'changes') opened[run.key] = true;
		filter = 'all';
		requestAnimationFrame(() => document.getElementById(`event-${id}`)?.scrollIntoView({ block: 'center' }));
	});

	async function splitOff(e: TicketEvent) {
		const ok = await confirmAction({
			title: 'Split into a new ticket?',
			message: 'This entry becomes the request of a new ticket for the same client and contact, and its attachments move with it.',
			confirmLabel: 'Split'
		});
		if (!ok) return;
		try {
			const n = await api.post<Ticket>(`/tickets/${t.id}/split`, { event_id: e.id });
			toast.success(`Split into ${ticketNumber(n.number)}.`);
			await goto(`/tickets/${n.id}`);
		} catch (err) {
			toast.error(err);
		}
	}
</script>

<section class="space-y-3" aria-label="Conversation">
	<div class="flex flex-wrap items-center gap-2">
		<Segmented
			label="Show"
			value={filter}
			onchange={(v) => (filter = v)}
			options={[
				{ value: 'all', label: 'All' },
				{ value: 'conversation', label: 'Conversation', count: counts.conversation },
				{ value: 'internal', label: 'Internal', count: counts.internal },
				{ value: 'system', label: 'System', count: counts.system }
			]}
		/>
	</div>

	{#if pinned.length}
		<section class="space-y-2" aria-label="Pinned">
			<h3 class="text-muted flex items-center gap-1.5 text-xs font-medium"><Pin class="size-3.5" aria-hidden="true" />Pinned</h3>
			<ol class="space-y-2">
				{#each pinned as e (e.id)}
					<li><TimelineEvent {e} {t} {tech} onsplit={splitOff} compact /></li>
				{/each}
			</ol>
		</section>
	{/if}

	<ol class="space-y-3" aria-label="Timeline">
		{#each rows as r (r.kind === 'event' ? r.e.id : r.key)}
			{#if r.kind === 'event'}
				<li id="event-{r.e.id}" class="scroll-mt-20">
					<TimelineEvent e={r.e} {t} {tech} onsplit={splitOff} />
				</li>
			{:else if opened[r.key]}
				<li>
					<button type="button" class="text-muted hover:text-fg flex items-center gap-1 px-1 text-xs" aria-expanded="true" onclick={() => (opened[r.key] = false)}>
						<ChevronDown class="size-3.5" aria-hidden="true" />Hide {r.events.length} changes
					</button>
					<ol class="mt-2 space-y-3">
						{#each r.events as e (e.id)}
							<li id="event-{e.id}" class="scroll-mt-20"><TimelineEvent {e} {t} {tech} onsplit={splitOff} /></li>
						{/each}
					</ol>
				</li>
			{:else}
				<li>
					<button type="button" class="text-muted hover:text-fg flex w-full items-center gap-2 px-1 text-left text-sm" aria-expanded="false" onclick={() => (opened[r.key] = true)}>
						<ArrowRightLeft class="size-3.5 shrink-0" aria-hidden="true" />
						<span class="min-w-0 flex-1">{r.events.length} changes by {[...new Set(r.events.map((e) => e.author_name))].join(', ')}</span>
						<ChevronRight class="size-3.5 shrink-0" aria-hidden="true" />
					</button>
				</li>
			{/if}
		{:else}
			<li class="text-muted px-1 text-sm">Nothing to show here.</li>
		{/each}
	</ol>
</section>
