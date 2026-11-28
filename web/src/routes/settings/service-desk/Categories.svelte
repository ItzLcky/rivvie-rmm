<script lang="ts">
	import { ArrowDown, ArrowUp, ChevronDown, ChevronRight, GripVertical, IndentDecrease, IndentIncrease, Pencil, Plus, Settings2, X } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { cx, plural } from '#lib/format.js';
	import { resource } from '#lib/resource.svelte.js';
	import { priorities } from '#lib/servicedesk/tickets.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { Board, Team, TicketCategory } from '#lib/types.js';
	import Async from '#lib/ui/Async.svelte';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Field from '#lib/ui/Field.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Modal from '#lib/ui/Modal.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Switch from '#lib/ui/Switch.svelte';

	/** Category › subcategory › item, three levels at most, edited as one tree. */
	let { boards, teams, onchange }: { boards: Board[]; teams: Team[]; onchange: () => void } = $props();

	const list = resource(() => api.get<TicketCategory[]>('/ticket-categories'));

	type Node = {
		key: string; id?: string; name: string; board_ids: string[]; default_priority: number | null; default_team_id: string | null; archived: boolean;
		children: Node[]; open: boolean;
	};
	let tree = $state<Node[] | null>(null);
	let saving = $state(false);
	let options = $state<Node | null>(null);
	let seq = 0;

	function build(all: TicketCategory[]): Node[] {
		const nodes = new Map<string, Node>(
			all.map((c) => [c.id, { key: c.id, id: c.id, name: c.name, board_ids: [...c.board_ids], default_priority: c.default_priority, default_team_id: c.default_team_id, archived: c.archived, children: [], open: true }])
		);
		const roots: Node[] = [];
		for (const c of all) (c.parent_id ? nodes.get(c.parent_id)?.children : roots)?.push(nodes.get(c.id)!);
		return roots;
	}
	const fresh = (name = ''): Node => ({ key: `new-${++seq}`, name, board_ids: [], default_priority: null, default_team_id: null, archived: false, children: [], open: true });

	/** Depth of the deepest path below (and including) a node. */
	const height = (n: Node): number => 1 + Math.max(0, ...n.children.map(height));

	function siblingsOf(n: Node, level: Node[] = tree!): Node[] | null {
		if (level.includes(n)) return level;
		for (const x of level) {
			const r = siblingsOf(n, x.children);
			if (r) return r;
		}
		return null;
	}
	function parentOf(n: Node, level: Node[] = tree!, parent: Node | null = null): Node | null | undefined {
		for (const x of level) {
			if (x === n) return parent;
			const r = parentOf(n, x.children, x);
			if (r !== undefined) return r;
		}
		return undefined;
	}
	function depthOf(n: Node): number {
		let d = 1;
		for (let p = parentOf(n); p; p = parentOf(p)) d++;
		return d;
	}
	function move(n: Node, d: -1 | 1) {
		const s = siblingsOf(n)!;
		const i = s.indexOf(n);
		if (i + d < 0 || i + d >= s.length) return;
		[s[i], s[i + d]] = [s[i + d], s[i]];
	}
	/** Under the sibling above it. */
	function indent(n: Node) {
		const s = siblingsOf(n)!;
		const i = s.indexOf(n);
		if (i < 1 || depthOf(s[i - 1]) + height(n) > 3) return;
		s.splice(i, 1);
		s[i - 1].children.push(n);
		s[i - 1].open = true;
	}
	/** Up to its parent's level, after the parent. */
	function outdent(n: Node) {
		const p = parentOf(n);
		if (!p) return;
		const s = siblingsOf(n)!;
		s.splice(s.indexOf(n), 1);
		const ps = siblingsOf(p)!;
		ps.splice(ps.indexOf(p) + 1, 0, n);
	}
	function remove(n: Node) {
		const s = siblingsOf(n)!;
		s.splice(s.indexOf(n), 1);
	}
	const canIndent = (n: Node) => {
		const s = siblingsOf(n)!;
		const i = s.indexOf(n);
		return i > 0 && depthOf(s[i - 1]) + height(n) <= 3;
	};

	// Drag a row onto a sibling to put it there.
	let dragging = $state<Node | null>(null);
	function drop(target: Node) {
		const n = dragging;
		dragging = null;
		if (!n || n === target) return;
		const s = siblingsOf(n)!;
		if (!s.includes(target)) return;
		const to = s.indexOf(target);
		s.splice(s.indexOf(n), 1);
		s.splice(to, 0, n);
	}

	function flatten(nodes: Node[], parent: string | null, out: Record<string, unknown>[] = []) {
		for (const n of nodes) {
			if (!n.name.trim()) continue;
			out.push({
				id: n.id, key: n.key, parent, name: n.name, board_ids: n.board_ids, default_priority: n.default_priority, default_team_id: n.default_team_id, archived: n.archived
			});
			flatten(n.children, n.key, out);
		}
		return out;
	}
	async function save(e: SubmitEvent) {
		e.preventDefault();
		saving = true;
		if (await attempt(() => api.put('/ticket-categories', { categories: flatten(tree!, null) }), 'Categories saved.')) {
			tree = null;
			list.reload();
			onchange();
		}
		saving = false;
	}
	const count = (nodes: Node[]): number => nodes.reduce((a, n) => a + 1 + count(n.children), 0);
	const boardName = (id: string) => boards.find((b) => b.id === id)?.name ?? 'a removed board';
	const tops = $derived((list.data ?? []).filter((c) => !c.parent_id));
	const childrenOf = (id: string) => (list.data ?? []).filter((c) => c.parent_id === id);
</script>

<section class="card" aria-labelledby="cats-h">
	<header class="border-border flex items-center justify-between gap-3 border-b px-5 py-3">
		<div>
			<h2 id="cats-h" class="font-semibold">Categories</h2>
			<p class="text-muted text-xs">What a ticket is about, up to three levels (category › subcategory › item). A category can be limited to some boards and set defaults for new tickets.</p>
		</div>
		<Button icon={Pencil} disabled={!list.data} onclick={() => (tree = build(list.data!))}>Edit</Button>
	</header>
	<Async res={list} compact>
		{#snippet children(all)}
			{#if all.length}
				<ul class="divide-border divide-y">
					{#each tops as c (c.id)}
						<li class="px-5 py-2.5 text-sm">
							<span class={cx('font-medium', c.archived && 'text-muted line-through')}>{c.name}</span>
							{#if c.board_ids.length}<span class="text-muted text-xs"> · {c.board_ids.map(boardName).join(', ')}</span>{/if}
							{#if childrenOf(c.id).length}
								<span class="text-muted block text-xs">{childrenOf(c.id).map((x) => x.name + (childrenOf(x.id).length ? ` (${childrenOf(x.id).length})` : '')).join(', ')}</span>
							{/if}
						</li>
					{/each}
				</ul>
			{:else}
				<EmptyState compact title="No categories yet" description="Add a few top-level ones, like Hardware, Software, Network and Accounts." />
			{/if}
		{/snippet}
	</Async>
</section>

{#snippet rows(nodes: Node[], depth: number)}
	<ol class={cx('space-y-1.5', depth > 1 && 'border-border mt-1.5 ml-5 border-l pl-3')}>
		{#each nodes as n, i (n.key)}
			<li
				draggable="true"
				ondragstart={(e) => {
					e.stopPropagation();
					dragging = n;
				}}
				ondragover={(e) => dragging && siblingsOf(dragging)?.includes(n) && e.preventDefault()}
				ondrop={(e) => {
					e.preventDefault();
					e.stopPropagation();
					drop(n);
				}}
				ondragend={() => (dragging = null)}
			>
				<div class={cx('flex items-center gap-1.5', dragging === n && 'opacity-50')}>
					<GripVertical class="text-subtle size-4 shrink-0 cursor-grab" aria-hidden="true" />
					{#if n.children.length}
						<IconButton size="sm" icon={n.open ? ChevronDown : ChevronRight} label="{n.open ? 'Collapse' : 'Expand'} {n.name}" onclick={() => (n.open = !n.open)} />
					{:else}
						<span class="w-7 shrink-0"></span>
					{/if}
					<Input aria-label={['Category', 'Subcategory', 'Item'][depth - 1] + ' name'} class={cx('min-w-0 flex-1', n.archived && 'text-muted line-through')} bind:value={n.name} maxlength={80} />
					{#if n.board_ids.length}<Badge title="Only on {n.board_ids.map(boardName).join(', ')}">{plural(n.board_ids.length, 'board')}</Badge>{/if}
					<IconButton size="sm" icon={Settings2} label="Options for {n.name}" onclick={() => (options = n)} />
					<IconButton size="sm" icon={ArrowUp} label="Move {n.name} up" disabled={i === 0} onclick={() => move(n, -1)} />
					<IconButton size="sm" icon={ArrowDown} label="Move {n.name} down" disabled={i === nodes.length - 1} onclick={() => move(n, 1)} />
					<IconButton size="sm" icon={IndentIncrease} label="Put {n.name} under the one above" disabled={!canIndent(n)} onclick={() => indent(n)} />
					<IconButton size="sm" icon={IndentDecrease} label="Move {n.name} up a level" disabled={depth === 1} onclick={() => outdent(n)} />
					<IconButton size="sm" icon={X} label="Remove {n.name}" onclick={() => remove(n)} />
				</div>
				{#if n.open && n.children.length}{@render rows(n.children, depth + 1)}{/if}
				{#if n.open && depth < 3}
					<Button size="xs" variant="ghost" icon={Plus} class={cx('mt-1', depth === 1 ? 'ml-14' : 'ml-14')} onclick={() => ((n.open = true), n.children.push(fresh()))}>
						Add {depth === 1 ? 'subcategory' : 'item'}
					</Button>
				{/if}
			</li>
		{/each}
	</ol>
{/snippet}

{#if tree}
	<Modal title="Categories" description="Drag rows, or use the arrows, to order them. Removing a category leaves its tickets without one." onclose={() => (tree = null)} size="lg">
		<form id="cats-form" class="space-y-3" onsubmit={save}>
			{#if tree.length}{@render rows(tree, 1)}{/if}
			<Button size="sm" variant="ghost" icon={Plus} onclick={() => tree!.push(fresh())}>Add category</Button>
			<p class="hint">{plural(count(tree), 'category', 'categories')}. Archived ones stay on old tickets but aren't offered for new ones.</p>
		</form>
		{#snippet footer()}
			<Button onclick={() => (tree = null)}>Cancel</Button>
			<Button variant="primary" type="submit" form="cats-form" loading={saving}>Save</Button>
		{/snippet}
	</Modal>
{/if}

{#if options}
	{@const n = options}
	<Modal title={n.name || 'Category'} description="Defaults apply when the category is chosen on a new ticket, to fields left empty." onclose={() => (options = null)} size="sm">
		<div class="space-y-4">
			<fieldset>
				<legend class="label">Used on</legend>
				<div class="flex flex-col items-start gap-1.5">
					{#each boards as b (b.id)}
						<Checkbox checked={n.board_ids.includes(b.id)} onchange={(on: boolean) => (n.board_ids = on ? [...n.board_ids, b.id] : n.board_ids.filter((x) => x !== b.id))}>{b.name}</Checkbox>
					{/each}
				</div>
				<p class="hint mt-1">None ticked: every board. Subcategories are limited by their parent too.</p>
			</fieldset>
			<Field label="Default priority" id="cat-prio">
				<Select
					id="cat-prio"
					class="w-full"
					value={n.default_priority ?? ''}
					onchange={(e) => (n.default_priority = e.currentTarget.value ? Number(e.currentTarget.value) : null)}
					options={[{ value: '', label: 'None' }, ...priorities.map((p) => ({ value: p.value, label: p.label }))]}
				/>
			</Field>
			<Field label="Default team" id="cat-team">
				<Select
					id="cat-team"
					class="w-full"
					value={n.default_team_id ?? ''}
					onchange={(e) => (n.default_team_id = e.currentTarget.value || null)}
					options={[{ value: '', label: 'None (the board’s)' }, ...teams.map((x) => ({ value: x.id, label: x.name }))]}
				/>
			</Field>
			<Switch bind:checked={n.archived}>Archived</Switch>
		</div>
		{#snippet footer()}<Button variant="primary" onclick={() => (options = null)}>Done</Button>{/snippet}
	</Modal>
{/if}
