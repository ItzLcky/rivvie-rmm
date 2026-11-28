<script lang="ts">
	import { Popover } from 'bits-ui';
	import { ListFilter, Plus, X } from '@lucide/svelte';
	import { page } from '$app/state';
	import { cx } from '#lib/format.js';
	import { clients } from '#lib/scope.svelte.js';
	import { session } from '#lib/session.svelte.js';
	import { filterFields, fixedOptions, values, type FilterField, type FilterOption } from '#lib/servicedesk/views.svelte.js';
	import type { CustomField, TicketMeta } from '#lib/types.js';
	import { setParams } from '#lib/url.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Select from '#lib/ui/Select.svelte';

	/**
	 * The ticket list's filters as chips: each names its field and values, opens its editor, and
	 * has a remove button. Everything is in the URL, so views and links carry it.
	 */
	let { meta, fields = [], scoped = false }: { meta: TicketMeta | null; fields?: CustomField[]; scoped?: boolean } = $props();

	const get = (k: string) => page.url.searchParams.get(k) ?? '';
	const custom: FilterField = { key: 'cf', label: 'Custom field', kind: 'multi' };
	const offered = $derived([...filterFields.filter((f) => !(scoped && f.key === 'client_id')), ...(fields.length ? [custom] : [])]);
	const isSet = (f: FilterField) => (f.kind === 'range' ? !!(get(`${f.key}_from`) || get(`${f.key}_to`)) : !!get(f.key));
	const active = $derived(offered.filter(isSet));

	function options(f: FilterField): FilterOption[] {
		if (fixedOptions[f.key]) return fixedOptions[f.key];
		const me = session.user ? [{ value: 'me', label: 'Me' }] : [];
		switch (f.key) {
			case 'board':
				return (meta?.boards ?? []).map((b) => ({ value: b.id, label: b.name }));
			case 'status_name':
				return [...new Set((meta?.boards ?? []).flatMap((b) => b.statuses.map((s) => s.name)))].map((n) => ({ value: n.toLowerCase(), label: n }));
			case 'assignee':
			case 'resource':
				return [...me, { value: 'none', label: f.key === 'assignee' ? 'Unassigned' : 'No resources' }, ...(meta?.technicians ?? []).map((t) => ({ value: t.id, label: t.name }))];
			case 'team':
				return [{ value: 'none', label: 'No team' }, ...(meta?.teams ?? []).map((t) => ({ value: t.id, label: t.name }))];
			case 'client_id':
				return [{ value: 'none', label: 'Triage (no client)' }, ...clients.list.map((c) => ({ value: c.id, label: c.name }))];
			case 'type_id':
				return [{ value: 'none', label: 'No type' }, ...(meta?.types ?? []).map((t) => ({ value: t.id, label: t.name }))];
			case 'category_id': {
				const all = meta?.categories ?? [];
				const label = (id: string | null): string => {
					const c = all.find((x) => x.id === id);
					return c ? [label(c.parent_id), c.name].filter(Boolean).join(' › ') : '';
				};
				return [{ value: 'none', label: 'No category' }, ...all.filter((c) => !c.archived).map((c) => ({ value: c.id, label: label(c.id) }))];
			}
			case 'tag':
				return (meta?.tags ?? []).map((t) => ({ value: t.id, label: t.name }));
			default:
				return [];
		}
	}

	function summary(f: FilterField): string {
		if (f.key === 'cf') {
			const field = fields.find((x) => x.id === get('cf'));
			return `${field?.label ?? 'Field'}${get('cfv') ? `: ${get('cfv')}` : ''}`;
		}
		if (f.kind === 'range') {
			const v = `${get(`${f.key}_from`)}|${get(`${f.key}_to`)}`;
			const preset = f.presets?.find((p) => p.value === v);
			if (preset) return `${f.label}: ${preset.label.toLowerCase()}`;
			const [a, b] = v.split('|');
			return `${f.label}: ${a ? `from ${a}` : ''}${a && b ? ' ' : ''}${b ? `to ${b}` : ''}`;
		}
		const opts = options(f);
		const vals = values(get(f.key));
		const names = vals.map((v) => opts.find((o) => o.value === v)?.label ?? v);
		if (f.kind === 'flag') return `${f.label}: ${names[0] ?? ''}`;
		return `${f.label}: ${names.length > 2 ? `${names.slice(0, 2).join(', ')} +${names.length - 2}` : names.join(', ')}`;
	}

	function clear(f: FilterField) {
		if (f.kind === 'range') setParams({ [`${f.key}_from`]: null, [`${f.key}_to`]: null });
		else if (f.key === 'cf') setParams({ cf: null, cfv: null });
		else setParams({ [f.key]: null });
	}
	function toggle(f: FilterField, v: string, on: boolean) {
		const cur = values(get(f.key)).filter((x) => x !== v);
		setParams({ [f.key]: (on ? [...cur, v] : cur).join(',') || null });
	}

	let open = $state(false);
	let editing = $state<FilterField | null>(null);
	let anchor = $state<HTMLElement | null>(null);
	let search = $state('');
	let addBtn = $state<HTMLElement | null>(null);
	function edit(f: FilterField | null, el: HTMLElement | null) {
		editing = f;
		anchor = el;
		search = '';
		open = true;
	}
	const shownOptions = $derived(editing ? options(editing).filter((o) => !search.trim() || o.label.toLowerCase().includes(search.trim().toLowerCase())) : []);
	const cfField = $derived(fields.find((x) => x.id === get('cf')));
	let cfv = $state(get('cfv'));
	$effect(() => {
		const v = cfv;
		const t = setTimeout(() => get('cf') && setParams({ cfv: v.trim() || null }), 300);
		return () => clearTimeout(t);
	});
</script>

<div class="flex min-w-0 flex-wrap items-center gap-1.5" role="group" aria-label="Filters">
	{#each active as f (f.key)}
		<span class="border-border bg-sunken inline-flex h-7 max-w-full items-center rounded-full border text-xs">
			<button class="hover:text-fg max-w-64 truncate rounded-l-full pr-1 pl-2.5 font-medium" onclick={(e) => edit(f, e.currentTarget.parentElement)}>{summary(f)}</button>
			<button class="text-muted hover:text-fg rounded-r-full px-1.5" aria-label="Remove the {f.label} filter" onclick={() => clear(f)}><X class="size-3.5" /></button>
		</span>
	{/each}
	<span bind:this={addBtn}>
		<Button size="sm" variant="ghost" icon={active.length ? Plus : ListFilter} onclick={() => edit(null, addBtn)}>{active.length ? 'Filter' : 'Add filter'}</Button>
	</span>
	{#if active.length > 1}
		<button class="link text-xs" onclick={() => setParams(Object.fromEntries(active.flatMap((f) => (f.kind === 'range' ? [`${f.key}_from`, `${f.key}_to`] : f.key === 'cf' ? ['cf', 'cfv'] : [f.key])).map((k) => [k, null])))}>Clear all</button>
	{/if}
</div>

<Popover.Root bind:open>
	<Popover.Portal>
		<Popover.Content
			customAnchor={anchor}
			side="bottom"
			align="start"
			sideOffset={6}
			collisionPadding={12}
			class="border-border bg-raised shadow-pop z-50 w-72 max-w-[calc(100vw-2rem)] rounded-lg border p-2 text-sm outline-none"
		>
			{#if !editing}
				<div class="text-muted px-2 pt-1 pb-1.5 text-xs font-medium">Filter by</div>
				<ul class="max-h-80 overflow-y-auto">
					{#each offered as f (f.key)}
						<li><button class="hover:bg-hover flex h-8 w-full items-center justify-between rounded-md px-2 text-left" onclick={() => ((editing = f), (search = ''))}>{f.label}{#if isSet(f)}<span class="text-accent text-xs">set</span>{/if}</button></li>
					{/each}
				</ul>
			{:else if editing.key === 'cf'}
				<div class="space-y-2 p-1">
					<Select
						aria-label="Custom field"
						class="w-full"
						value={get('cf')}
						onchange={(e) => {
							cfv = '';
							setParams({ cf: e.currentTarget.value, cfv: null });
						}}
						options={[{ value: '', label: 'Choose a field' }, ...fields.map((f) => ({ value: f.id, label: f.label }))]}
					/>
					{#if cfField}
						{#if cfField.kind === 'select' || cfField.kind === 'bool'}
							<Select
								aria-label="{cfField.label} value"
								class="w-full"
								value={get('cfv')}
								onchange={(e) => setParams({ cfv: e.currentTarget.value })}
								options={[{ value: '', label: 'Has a value' }, ...(cfField.kind === 'bool' ? ['yes', 'no'] : cfField.options).map((o) => ({ value: o, label: o }))]}
							/>
						{:else}
							<Input type={cfField.kind === 'number' ? 'number' : cfField.kind === 'date' ? 'date' : 'text'} aria-label="{cfField.label} value" placeholder={cfField.kind === 'text' ? 'Contains…' : 'Has a value'} class="w-full" bind:value={cfv} />
						{/if}
					{/if}
				</div>
			{:else if editing.kind === 'range'}
				{@const f = editing}
				<div class="text-muted px-1 pb-1.5 text-xs font-medium">{f.label}</div>
				<div class="flex flex-col">
					{#each f.presets ?? [] as p (p.value)}
						{@const [a, b] = p.value.split('|')}
						<button
							class={cx('hover:bg-hover flex h-8 items-center rounded-md px-2 text-left', `${get(`${f.key}_from`)}|${get(`${f.key}_to`)}` === p.value && 'text-accent font-medium')}
							onclick={() => setParams({ [`${f.key}_from`]: a || null, [`${f.key}_to`]: b || null })}>{p.label}</button
						>
					{/each}
				</div>
				<div class="border-border mt-1.5 grid grid-cols-2 gap-2 border-t p-1 pt-2.5">
					<label class="text-muted text-xs">From<Input type="date" class="mt-1 w-full" value={/^\d{4}-/.test(get(`${f.key}_from`)) ? get(`${f.key}_from`) : ''} onchange={(e) => setParams({ [`${f.key}_from`]: e.currentTarget.value || null })} /></label>
					<label class="text-muted text-xs">To<Input type="date" class="mt-1 w-full" value={/^\d{4}-/.test(get(`${f.key}_to`)) ? get(`${f.key}_to`) : ''} onchange={(e) => setParams({ [`${f.key}_to`]: e.currentTarget.value || null })} /></label>
				</div>
			{:else if editing.kind === 'flag'}
				{@const f = editing}
				<div class="text-muted px-1 pb-1.5 text-xs font-medium">{f.label}</div>
				{#each [{ value: '', label: 'Either' }, ...options(f)] as o (o.value)}
					<button class={cx('hover:bg-hover flex h-8 w-full items-center rounded-md px-2 text-left', get(f.key) === o.value && 'text-accent font-medium')} onclick={() => setParams({ [f.key]: o.value || null })}>{o.label}</button>
				{/each}
			{:else}
				{@const f = editing}
				<div class="text-muted flex items-center justify-between px-1 pb-1.5 text-xs font-medium">{f.label}{#if get(f.key)}<button class="link" onclick={() => clear(f)}>Clear</button>{/if}</div>
				{#if options(f).length > 8}<Input class="mb-1.5 w-full" placeholder="Find…" aria-label="Find a {f.label.toLowerCase()}" bind:value={search} />{/if}
				<ul class="max-h-72 overflow-y-auto">
					{#each shownOptions as o (o.value)}
						<li class="hover:bg-hover rounded-md px-2 py-1.5">
							<Checkbox checked={values(get(f.key)).includes(o.value)} onchange={(on) => toggle(f, o.value, on)}>{o.label}</Checkbox>
						</li>
					{:else}
						<li class="text-muted px-2 py-2 text-xs">Nothing to choose.</li>
					{/each}
				</ul>
			{/if}
		</Popover.Content>
	</Popover.Portal>
</Popover.Root>
