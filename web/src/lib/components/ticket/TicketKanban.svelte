<script lang="ts">
	import { goto } from '$app/navigation';
	import { api } from '#lib/api.js';
	import { cx, num } from '#lib/format.js';
	import { liveReload } from '#lib/live.svelte.js';
	import { resource } from '#lib/resource.svelte.js';
	import { allowedStatuses } from '#lib/servicedesk/rules.js';
	import { categoryOf, ticketMeta, ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import type { Kanban, KanbanColumn, ListTicket } from '#lib/servicedesk/types.js';
	import { withStatusGate } from '#lib/servicedesk/views.svelte.js';
	import { can } from '#lib/session.svelte.js';
	import { toast } from '#lib/toast.svelte.js';
	import type { Ticket, TicketWorkflow } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import ErrorState from '#lib/ui/ErrorState.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import PriorityBadge from './PriorityBadge.svelte';
	import QuickPick from './QuickPick.svelte';
	import SlaBadge from './SlaBadge.svelte';

	/**
	 * One board as columns of its statuses. Cards move by dragging, or from the keyboard: arrows
	 * move between cards, Enter opens one, Space previews it, `m` moves it (another column, up or
	 * down). A move into a status that needs a resolution asks for it.
	 */
	let { boardId, query, current, onpeek }: { boardId: string; query: string; current?: string | null; onpeek: (t: Ticket) => void } = $props();

	const board = resource(() => api.get<Kanban<ListTicket>>(`/tickets/kanban?board_id=${boardId}${query ? `&${query}` : ''}`));
	liveReload(() => board.reload(), (e) => e.type === 'ticket', { debounceMs: 1200 });
	const columns = $derived(board.data?.columns ?? []);

	const dot: Record<string, string> = { info: 'bg-info', accent: 'bg-accent', warning: 'bg-warning', success: 'bg-success', danger: 'bg-danger', neutral: 'bg-subtle' };
	const initials = (n: string | null) => (n ?? '').split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0]!.toUpperCase()).join('');
	const editable = $derived(can('technician'));
	// The board's allowed moves (transitions); admins may make any.
	let workflow = $state<TicketWorkflow | undefined>(undefined);
	$effect(() => {
		ticketMeta().then((m) => (workflow = m.workflow));
	});
	const mayMove = (t: ListTicket, to: string) => allowedStatuses(workflow, boardId, t.status_id, [{ id: to }], can('admin')).length > 0;

	async function more(c: KanbanColumn<ListTicket>) {
		if (!c.next) return;
		try {
			const r = await api.get<Kanban<ListTicket>>(`/tickets/kanban?board_id=${boardId}&status_id=${c.status.id}&after=${encodeURIComponent(c.next)}${query ? `&${query}` : ''}`);
			const got = r.columns[0];
			if (!got || !board.data) return;
			board.update((d) => ({ ...d, columns: d.columns.map((x) => (x.status.id === c.status.id ? { ...x, items: [...x.items, ...got.items], next: got.next } : x)) }));
		} catch (e) {
			toast.error(e);
		}
	}

	/** Puts `t` at `index` of column `to` (counted without `t`). */
	async function move(t: ListTicket, to: string, index: number) {
		const target = columns.find((c) => c.status.id === to);
		if (!target) return;
		if (!mayMove(t, to)) {
			toast.error(`This board doesn't allow moving ${ticketNumber(t.number)} from ${t.status_name} to ${target.status.name}.`);
			return;
		}
		const rest = target.items.filter((x) => x.id !== t.id);
		const i = Math.max(0, Math.min(index, rest.length));
		const above = rest[i - 1]?.id ?? null;
		const below = rest[i]?.id ?? null;
		const ok = await withStatusGate(t, () => api.post(`/tickets/${t.id}/move`, { status_id: to, above, below }));
		if (ok) {
			// Show it where it was dropped now; the reload confirms.
			board.update((d) => ({
				...d,
				columns: d.columns.map((c) => {
					const items = c.items.filter((x) => x.id !== t.id);
					const moved = c.total + (c.status.id === to ? 1 : 0) - (t.status_id === c.status.id ? 1 : 0);
					if (c.status.id === to) items.splice(i, 0, { ...t, status_id: to, status_name: c.status.name, status_category: c.status.category });
					return { ...c, items, total: moved };
				})
			}));
			focusId = t.id;
			board.reload();
		}
	}

	// Dragging.
	let dragging = $state<ListTicket | null>(null);
	let dropAt = $state<{ col: string; index: number } | null>(null);
	function over(e: DragEvent, col: string, el: HTMLElement) {
		if (!dragging) return;
		e.preventDefault();
		const cards = [...el.querySelectorAll<HTMLElement>('[data-card]')].filter((c) => c.dataset.card !== dragging!.id);
		let index = cards.length;
		for (let i = 0; i < cards.length; i++) {
			const r = cards[i].getBoundingClientRect();
			if (e.clientY < r.top + r.height / 2) {
				index = i;
				break;
			}
		}
		dropAt = { col, index };
	}
	function drop(e: DragEvent) {
		e.preventDefault();
		const t = dragging;
		const at = dropAt;
		dragging = null;
		dropAt = null;
		if (t && at) move(t, at.col, at.index);
	}

	// Keyboard.
	let focusId = $state<string | null>(null);
	let root = $state<HTMLElement | null>(null);
	$effect(() => {
		void columns;
		if (focusId) setTimeout(() => root?.querySelector<HTMLElement>(`[data-card="${focusId}"]`)?.focus({ preventScroll: false }), 0);
	});
	let moving = $state<ListTicket | null>(null);
	function cardKey(e: KeyboardEvent, t: ListTicket, ci: number, i: number) {
		if (e.ctrlKey || e.metaKey || e.altKey) return;
		const go = (c: number, r: number) => {
			const col = columns[c];
			if (!col) return;
			const card = col.items[Math.max(0, Math.min(r, col.items.length - 1))];
			if (card) {
				focusId = card.id;
				root?.querySelector<HTMLElement>(`[data-card="${card.id}"]`)?.focus();
			}
		};
		if (e.key === 'ArrowDown' || e.key === 'j') go(ci, i + 1);
		else if (e.key === 'ArrowUp' || e.key === 'k') go(ci, i - 1);
		else if (e.key === 'ArrowRight') {
			let c = ci + 1;
			while (columns[c] && !columns[c].items.length) c++;
			go(c, i);
		} else if (e.key === 'ArrowLeft') {
			let c = ci - 1;
			while (columns[c] && !columns[c].items.length) c--;
			go(c, i);
		} else if (e.key === 'Enter') goto(`/tickets/${t.id}`);
		else if (e.key === ' ') onpeek(t);
		else if (e.key === 'm' && editable) moving = t;
		else return;
		e.preventDefault();
		e.stopPropagation();
	}
	const moveOptions = $derived.by(() => {
		const t = moving;
		if (!t) return [];
		const col = columns.find((c) => c.status.id === t.status_id);
		const i = col?.items.findIndex((x) => x.id === t.id) ?? -1;
		return [
			...(i > 0 ? [{ value: 'up', label: 'Move up' }] : []),
			...(col && i >= 0 && i < col.items.length - 1 ? [{ value: 'down', label: 'Move down' }] : []),
			...columns.filter((c) => c.status.id !== t.status_id && mayMove(t, c.status.id)).map((c) => ({ value: c.status.id, label: `To ${c.status.name}` }))
		];
	});
	function pickMove(v: string) {
		const t = moving!;
		moving = null;
		const col = columns.find((c) => c.status.id === t.status_id);
		const i = col?.items.findIndex((x) => x.id === t.id) ?? 0;
		if (v === 'up') move(t, t.status_id, i - 1);
		else if (v === 'down') move(t, t.status_id, i + 1);
		else move(t, v, 0);
	}
</script>

{#if board.error && !board.data}
	<div class="card"><ErrorState error={board.error} onretry={() => board.reload()} /></div>
{:else}
	<div bind:this={root} class="relative flex snap-x gap-3 overflow-x-auto pb-2" role="region" aria-label="Board {board.data?.board.name ?? ''}" aria-busy={board.busy || undefined}>
		{#if board.loading}
			{#each Array(4) as _, i (i)}<div class="card w-72 shrink-0 space-y-2 p-3"><Skeleton class="h-4 w-1/2" /><Skeleton class="h-16 w-full" /><Skeleton class="h-16 w-full" /></div>{/each}
		{/if}
		{#each columns as c, ci (c.status.id)}
			<section
				class={cx('bg-sunken border-border flex max-h-[calc(100dvh-14rem)] w-[85%] max-w-80 shrink-0 snap-start flex-col rounded-lg border sm:w-72', dropAt?.col === c.status.id && 'outline-accent outline-2')}
				aria-label="{c.status.name}, {c.total} tickets"
				ondragover={(e) => over(e, c.status.id, e.currentTarget)}
				ondragleave={(e) => e.currentTarget === e.target && (dropAt = null)}
				ondrop={drop}
			>
				<header class="flex items-center gap-2 px-3 py-2">
					<span class={cx('size-2 rounded-full', dot[categoryOf(c.status.category).tone] ?? 'bg-subtle')} aria-hidden="true"></span>
					<h3 class="min-w-0 flex-1 truncate text-sm font-semibold">{c.status.name}</h3>
					<span class="text-muted tabular text-xs">{num(c.total)}{c.total_exact ? '' : '+'}</span>
				</header>
				<ol class="min-h-12 flex-1 space-y-2 overflow-y-auto px-2 pb-2">
					{#each c.items as t, i (t.id)}
						{#if dropAt?.col === c.status.id && dropAt.index === i && dragging?.id !== t.id}<li class="bg-accent h-0.5 rounded" aria-hidden="true"></li>{/if}
						<li>
							<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
							<article
								data-card={t.id}
								tabindex={focusId === t.id || (!focusId && ci === 0 && i === 0) ? 0 : -1}
								draggable={editable}
								ondragstart={(e) => {
									dragging = t;
									e.dataTransfer?.setData('text/plain', ticketNumber(t.number));
								}}
								ondragend={() => ((dragging = null), (dropAt = null))}
								onfocus={() => (focusId = t.id)}
								onkeydown={(e) => cardKey(e, t, ci, i)}
								onclick={(e) => !(e.target as HTMLElement).closest('a') && onpeek(t)}
								aria-label="{ticketNumber(t.number)} {t.subject}"
								class={cx(
									'bg-raised border-border hover:border-border-strong focus-visible:outline-accent cursor-pointer rounded-md border p-2.5 text-sm shadow-card outline-none focus-visible:outline-2',
									current === t.id && 'border-accent',
									dragging?.id === t.id && 'opacity-50'
								)}
							>
								<div class="text-muted flex items-center gap-2 text-xs">
									<span class="font-mono">{ticketNumber(t.number)}</span>
									<PriorityBadge priority={t.priority} />
									<span class="ml-auto"><SlaBadge ticket={t} /></span>
								</div>
								<a href="/tickets/{t.id}" tabindex="-1" class={cx('hover:text-accent mt-1 line-clamp-2 block', t.unread ? 'font-semibold' : 'font-medium')}>{t.subject}</a>
								<div class="text-muted mt-1.5 flex items-center gap-2 text-xs">
									<span class="min-w-0 flex-1 truncate">{t.client_name ?? 'Triage'}</span>
									{#if t.assignee_name}
										<span class="bg-accent-soft text-accent-ink inline-flex size-6 shrink-0 items-center justify-center rounded-full text-[10px] font-semibold" title={t.assignee_name}><span aria-hidden="true">{initials(t.assignee_name)}</span><span class="sr-only">Owner {t.assignee_name}</span></span>
									{:else}<span>Unassigned</span>{/if}
								</div>
							</article>
						</li>
					{/each}
					{#if dropAt?.col === c.status.id && dropAt.index >= c.items.filter((x) => x.id !== dragging?.id).length}<li class="bg-accent h-0.5 rounded" aria-hidden="true"></li>{/if}
					{#if !c.items.length}<li class="text-muted py-3 text-center text-xs">{editable ? 'Drop a ticket here' : 'Nothing here'}</li>{/if}
				</ol>
				{#if c.next}<div class="border-border border-t p-1.5"><Button size="sm" variant="ghost" class="w-full" onclick={() => more(c)}>Show more</Button></div>{/if}
			</section>
		{/each}
	</div>
	<p class="text-muted mt-1 text-xs">Drag cards between columns, or use the arrow keys and press <kbd class="kbd">m</kbd> to move one.</p>
{/if}

{#if moving}
	<QuickPick title="Move {ticketNumber(moving.number)}" options={moveOptions} onpick={pickMove} onclose={() => (moving = null)} />
{/if}
