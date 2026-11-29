<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { BookmarkPlus, PanelLeftClose, PanelLeftOpen, Users } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { cx, num } from '#lib/format.js';
	import { prefs, setPref } from '#lib/prefs.svelte.js';
	import { can, session } from '#lib/session.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { BuiltinView } from '#lib/servicedesk/views.svelte.js';
	import { viewKeys } from '#lib/servicedesk/views.svelte.js';
	import type { TicketSavedView, TicketViewCounts } from '#lib/servicedesk/types.js';
	import type { Board } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Field from '#lib/ui/Field.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Menu, { type MenuItem } from '#lib/ui/Menu.svelte';
	import Modal from '#lib/ui/Modal.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Switch from '#lib/ui/Switch.svelte';

	/**
	 * The ticket list's views: built-in ones with their counts, the boards with their open
	 * tickets, then saved views (the user's own, in their order, then shared ones). A rail from
	 * `lg`, a dropdown below.
	 */
	let {
		views,
		counts,
		boards,
		saved,
		onsaved,
		columnTable,
		defaultHidden
	}: {
		views: BuiltinView[];
		counts: TicketViewCounts | undefined;
		boards: Board[];
		saved: TicketSavedView[];
		onsaved: () => void;
		columnTable: string;
		defaultHidden: string[];
	} = $props();

	const orderKey = $derived(`${columnTable}:order`);
	const get = (k: string) => page.url.searchParams.get(k) ?? '';

	/** The URL's state, as a view stores it. */
	function currentQuery(): string {
		const u = new URLSearchParams();
		for (const k of viewKeys) if (get(k)) u.set(k, get(k));
		return u.toString();
	}
	const canon = (q: string) => [...new URLSearchParams(q).entries()].filter(([k]) => k !== 'client').sort(([a], [b]) => a.localeCompare(b)).map(([k, v]) => `${k}=${v}`).join('&');
	const here = $derived(canon(currentQuery()));
	const activeSaved = $derived(saved.find((v) => canon(v.query) === here));
	// A built-in view or a board is current when the URL holds nothing else.
	const activeBuiltin = $derived(activeSaved ? null : here === '' ? 'open' : /^view=[a-z_]+$/.test(here) ? here.slice(5) : null);
	const activeBoard = $derived(!activeSaved && /^board=[^&]+$/.test(here) ? here.slice(6) : null);

	const href = (q: Record<string, string>) => {
		const u = new URLSearchParams(q);
		if (get('client')) u.set('client', get('client'));
		const s = u.toString();
		return s ? `/tickets?${s}` : '/tickets';
	};
	function openSaved(v: TicketSavedView) {
		if (v.hidden_columns) setPref('columns', { ...prefs.columns, [columnTable]: v.hidden_columns, ...(v.column_order ? { [orderKey]: v.column_order } : {}) });
		else if (v.column_order) setPref('columns', { ...prefs.columns, [orderKey]: v.column_order });
		goto(href(Object.fromEntries(new URLSearchParams(v.query))));
	}

	const mine = $derived(saved.filter((v) => v.owner_id === session.user?.id));
	const shared = $derived(saved.filter((v) => v.owner_id !== session.user?.id));
	const count = (v: BuiltinView) => (v.count && counts ? (counts[v.count] as number | undefined) : undefined);

	let collapsed = $state(false);
	try {
		collapsed = localStorage.getItem('rmm.ticketRail') === 'collapsed';
	} catch {
		/* storage blocked */
	}
	function collapse(on: boolean) {
		collapsed = on;
		try {
			localStorage.setItem('rmm.ticketRail', on ? 'collapsed' : 'open');
		} catch {
			/* storage blocked */
		}
	}

	// Saving and managing.
	let saving = $state(false);
	let name = $state('');
	let share = $state(false);
	let withColumns = $state(true);
	let busy = $state(false);
	async function save(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		const ok = await attempt(
			() =>
				api.post('/saved-views', {
					page: 'tickets',
					name: name.trim(),
					query: currentQuery(),
					shared: share,
					hidden_columns: withColumns ? (prefs.columns?.[columnTable] ?? defaultHidden) : null,
					column_order: withColumns ? (prefs.columns?.[orderKey] ?? null) : null
				}),
			`View ${name.trim()} saved.`
		);
		busy = false;
		if (ok) {
			saving = false;
			onsaved();
		}
	}
	async function update(v: TicketSavedView) {
		if (await attempt(() => api.put(`/saved-views/${v.id}`, { query: currentQuery(), hidden_columns: prefs.columns?.[columnTable] ?? defaultHidden, column_order: prefs.columns?.[orderKey] ?? null }), `${v.name} updated.`)) onsaved();
	}
	async function remove(v: TicketSavedView) {
		const ok = await confirmAction({ title: `Delete ${v.name}?`, message: v.shared ? 'It is shared: everyone loses it.' : undefined, confirmLabel: 'Delete', danger: true });
		if (ok && (await attempt(() => api.del(`/saved-views/${v.id}`), `${v.name} deleted.`))) onsaved();
	}
	async function move(v: TicketSavedView, by: number) {
		const ids = mine.map((x) => x.id);
		const i = ids.indexOf(v.id);
		const j = i + by;
		if (j < 0 || j >= ids.length) return;
		[ids[i], ids[j]] = [ids[j], ids[i]];
		if (await attempt(() => api.put('/saved-views/order', { page: 'tickets', ids }))) onsaved();
	}
	async function makeDefault(body: { view_id?: string; builtin?: string }, label: string) {
		if (await attempt(() => api.put('/saved-views/default', { page: 'tickets', ...body }), `Tickets now opens on ${label}.`)) onsaved();
	}

	const savedMenu = (v: TicketSavedView): MenuItem[] => [
		{ label: v.is_default ? 'Opens by default' : 'Open on this by default', disabled: v.is_default, onSelect: () => makeDefault({ view_id: v.id }, v.name) },
		...(v.can_edit
			? [
					{ label: 'Replace with what’s shown now', onSelect: () => update(v) },
					...(can('technician') ? [{ label: v.shared ? 'Stop sharing' : 'Share with the team', onSelect: async () => (await attempt(() => api.put(`/saved-views/${v.id}`, { shared: !v.shared }))) && onsaved() }] : []),
					...(v.owner_id === session.user?.id ? [{ label: 'Move up', onSelect: () => move(v, -1) }, { label: 'Move down', onSelect: () => move(v, 1) }] : []),
					{ separator: true } as MenuItem,
					{ label: 'Delete', danger: true, onSelect: () => remove(v) }
				]
			: [])
	];

	// Phones: one dropdown with every view.
	const phoneValue = $derived(activeSaved ? `s:${activeSaved.id}` : activeBoard ? `b:${activeBoard}` : activeBuiltin ? `v:${activeBuiltin}` : '');
	function phonePick(v: string) {
		const [kind, id] = [v.slice(0, 1), v.slice(2)];
		if (kind === 'v') goto(href(id === 'open' ? {} : { view: id }));
		else if (kind === 'b') goto(href({ board: id }));
		else if (kind === 's') {
			const sv = saved.find((x) => x.id === id);
			if (sv) openSaved(sv);
		}
	}
	const item = 'hover:bg-hover flex h-8 w-full min-w-0 items-center gap-2 rounded-md px-2 text-left text-sm';
	const on = 'bg-accent-soft text-accent-ink font-medium hover:bg-accent-soft';
</script>

<!-- Phones and tablets: a dropdown. -->
<div class="mb-3 flex items-center gap-2 lg:hidden">
	<Select
		aria-label="View"
		class="min-w-0 flex-1"
		value={phoneValue}
		onchange={(e) => phonePick(e.currentTarget.value)}
		options={[
			...(phoneValue ? [] : [{ value: '', label: 'Custom filters' }]),
			...views.map((v) => ({ value: `v:${v.value}`, label: `${v.label}${count(v) !== undefined ? ` (${num(count(v))})` : ''}` })),
			...boards.map((b) => ({ value: `b:${b.id}`, label: `Board: ${b.name}${counts?.boards?.[b.id] !== undefined ? ` (${num(counts.boards[b.id])})` : ''}` })),
			...saved.map((v) => ({ value: `s:${v.id}`, label: `Saved: ${v.name}` }))
		]}
	/>
	<IconButton icon={BookmarkPlus} label="Save this view" onclick={() => ((name = ''), (share = false), (withColumns = true), (saving = true))} />
</div>

<!-- From lg: a rail. -->
{#if collapsed}
	<div class="hidden shrink-0 lg:block">
		<IconButton icon={PanelLeftOpen} label="Show views" onclick={() => collapse(false)} />
	</div>
{:else}
	<nav class="hidden w-56 shrink-0 lg:block" aria-label="Ticket views">
		<div class="mb-1 flex items-center justify-between">
			<h2 class="text-muted px-2 text-xs font-medium">Views</h2>
			<IconButton icon={PanelLeftClose} label="Hide views" size="sm" onclick={() => collapse(true)} />
		</div>
		<ul class="space-y-px">
			{#each views as v, i (v.value)}
				<li>
					<a class={cx(item, activeBuiltin === v.value && on)} href={href(v.value === 'open' ? {} : { view: v.value })} aria-current={activeBuiltin === v.value ? 'page' : undefined} title={i < 10 ? `g then ${(i + 1) % 10}` : undefined}>
						<span class="min-w-0 flex-1 truncate">{v.label}</span>
						{#if count(v)}<span class="text-muted tabular text-xs">{num(count(v))}</span>{/if}
					</a>
				</li>
			{/each}
		</ul>
		{#if boards.length}
			<h2 class="text-muted mt-4 mb-1 px-2 text-xs font-medium">Boards</h2>
			<ul class="space-y-px">
				{#each boards as b (b.id)}
					<li>
						<a class={cx(item, activeBoard === b.id && on)} href={href({ board: b.id })} aria-current={activeBoard === b.id ? 'page' : undefined}>
							<span class="min-w-0 flex-1 truncate">{b.name}</span>
							{#if counts?.boards?.[b.id]}<span class="text-muted tabular text-xs">{num(counts.boards[b.id])}</span>{/if}
						</a>
					</li>
				{/each}
			</ul>
		{/if}
		<div class="mt-4 mb-1 flex items-center justify-between">
			<h2 class="text-muted px-2 text-xs font-medium">Saved views</h2>
			<IconButton icon={BookmarkPlus} label="Save this view" size="sm" onclick={() => ((name = ''), (share = false), (withColumns = true), (saving = true))} />
		</div>
		<ul class="space-y-px">
			{#each [...mine, ...shared] as v (v.id)}
				<li class="group/view flex items-center">
					<button class={cx(item, 'flex-1', activeSaved?.id === v.id && on)} onclick={() => openSaved(v)} aria-current={activeSaved?.id === v.id ? 'page' : undefined}>
						<span class="min-w-0 flex-1 truncate">{v.name}</span>
						{#if v.shared}<Users class="text-subtle size-3.5 shrink-0" aria-label="shared" />{/if}
					</button>
					<Menu items={savedMenu(v)} label="{v.name} options" />
				</li>
			{:else}
				<li class="text-muted px-2 py-1 text-xs">Filter the list, then save it here.</li>
			{/each}
		</ul>
		{#if activeBuiltin}
			<button class="link mt-3 px-2 text-xs" onclick={() => makeDefault({ builtin: activeBuiltin! }, views.find((v) => v.value === activeBuiltin)?.label ?? activeBuiltin!)}>Open on this view by default</button>
		{/if}
	</nav>
{/if}

{#if saving}
	<Modal title="Save this view" description="The filters, grouping, layout and sort you have now." onclose={() => (saving = false)} size="sm">
		<form id="save-ticket-view" class="space-y-4" onsubmit={save}>
			<Field label="Name" id="ticket-view-name"><Input id="ticket-view-name" bind:value={name} maxlength={60} required /></Field>
			<Checkbox bind:checked={withColumns}>Remember the columns and their order</Checkbox>
			{#if can('technician')}<div><Switch bind:checked={share}>Share with everyone on the team</Switch></div>{/if}
		</form>
		{#snippet footer()}
			<Button variant="ghost" onclick={() => (saving = false)}>Cancel</Button>
			<Button variant="primary" type="submit" form="save-ticket-view" loading={busy} disabled={!name.trim()}>Save view</Button>
		{/snippet}
	</Modal>
{/if}
