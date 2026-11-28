<script lang="ts">
	import { FolderPlus, Plus, Trash2 } from '@lucide/svelte';
	import { conditionFields, isGroup, noValue, opLabels, type ValueKind } from '#lib/servicedesk/rules.js';
	import type { RuleCondition, RuleGroup } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Select from '#lib/ui/Select.svelte';
	import type { Lookups } from './lookups.js';
	import PickMany from './PickMany.svelte';
	import Self from './ConditionGroup.svelte';

	/** A group of conditions, all or any, with nested groups (three levels at most). */
	let { group = $bindable(), lk, depth = 1, onremove, idp = 'c' }: { group: RuleGroup; lk: Lookups; depth?: number; onremove?: () => void; idp?: string } = $props();

	const kindOf = (field: string): ValueKind => conditionFields.find((f) => f.field === field)?.kind ?? 'text';
	const opsOf = (field: string) => conditionFields.find((f) => f.field === field)?.ops ?? ['is'];
	const list = (k: ValueKind) =>
		({ board: lk.boards, status: lk.statuses, type: lk.types, category: lk.categories, client: lk.clients, user: lk.users, team: lk.teams, mailbox: lk.mailboxes, tag: lk.tags })[k as string] ?? [];

	function blank(field: string): RuleCondition {
		const k = kindOf(field);
		const op = opsOf(field)[0];
		const value: unknown = { priority: 1, bool: true, status_category: 'new', source: 'email', approval: 'pending', calendar: null, text: '' }[k as string] ?? [];
		return { field, op, value, ...(k === 'custom' ? { name: '' } : {}) };
	}
	function setField(i: number, field: string) {
		group.items[i] = blank(field);
	}
	function setOp(c: RuleCondition, op: string) {
		const k = kindOf(c.field);
		c.op = op;
		if (noValue(op)) delete c.value;
		else if (c.value === undefined) c.value = blank(c.field).value;
		// Priority bounds take one number; "is" may take several.
		if (k === 'priority' && Array.isArray(c.value)) c.value = c.value[0] ?? 1;
	}
	const fieldOptions = conditionFields.map((f) => ({ value: f.field, label: f.label }));
	const ids = (v: unknown): string[] => (Array.isArray(v) ? (v as string[]) : typeof v === 'string' && v ? [v] : []);
</script>

<div class="border-border space-y-2 rounded-md border p-3 {depth > 1 ? 'bg-sunken/50' : ''}">
	<div class="flex flex-wrap items-center gap-2 text-sm">
		<span>Match</span>
		<Select class="w-auto" aria-label="Match all or any" bind:value={group.match} options={[{ value: 'all', label: 'all of these' }, { value: 'any', label: 'any of these' }]} />
		{#if onremove}
			<IconButton class="ml-auto" icon={Trash2} size="sm" variant="danger-ghost" label="Remove this group" onclick={onremove} />
		{/if}
	</div>
	{#if !group.items.length}
		<p class="text-muted text-xs">{depth === 1 ? 'No conditions: every ticket matches.' : 'An empty group matches every ticket.'}</p>
	{/if}
	<ul class="space-y-2">
		{#each group.items as item, i (i)}
			<li>
				{#if isGroup(item)}
					<Self group={group.items[i] as RuleGroup} {lk} depth={depth + 1} idp="{idp}-{i}" onremove={() => group.items.splice(i, 1)} />
				{:else}
					{@const c = item}
					{@const k = kindOf(c.field)}
					<div class="flex flex-col gap-2 sm:flex-row sm:flex-wrap sm:items-start">
						<Select class="sm:w-48" aria-label="Field" bind:value={() => c.field, (v) => setField(i, v)} options={fieldOptions} />
						{#if k === 'custom'}
							<Input class="sm:w-36" aria-label="Custom field name" placeholder="field_name" bind:value={c.name} />
						{/if}
						<Select class="sm:w-44" aria-label="Test" bind:value={() => c.op, (v) => setOp(c, v)} options={opsOf(c.field).map((o) => ({ value: o, label: k === 'calendar' ? (o === 'in' ? 'inside' : 'outside') : (opLabels[o] ?? o) }))} />
						<div class="min-w-0 flex-1">
							{#if noValue(c.op)}
								<span class="sr-only">No value needed</span>
							{:else if ['board', 'status', 'type', 'category', 'client', 'user', 'team', 'mailbox', 'tag'].includes(k)}
								<PickMany id="{idp}-{i}-v" label="Values" placeholder="Choose…" items={list(k)} bind:value={() => ids(c.value), (v) => (c.value = v)} />
							{:else if k === 'priority'}
								<Select aria-label="Priority" bind:value={() => String(Array.isArray(c.value) ? c.value[0] : c.value), (v) => (c.value = Number(v))} options={lk.priorities} />
							{:else if k === 'status_category'}
								<Select aria-label="Status category" bind:value={() => String(c.value ?? ''), (v) => (c.value = v)} options={lk.statusCategories} />
							{:else if k === 'source'}
								<Select aria-label="Source" bind:value={() => String(c.value ?? ''), (v) => (c.value = v)} options={lk.sources} />
							{:else if k === 'approval'}
								<Select aria-label="Approval" bind:value={() => String(c.value ?? ''), (v) => (c.value = v)} options={[{ value: 'none', label: 'Not asked' }, { value: 'pending', label: 'Waiting' }, { value: 'approved', label: 'Approved' }, { value: 'rejected', label: 'Rejected' }]} />
							{:else if k === 'bool'}
								<Select aria-label="Value" bind:value={() => (c.value ? 'yes' : 'no'), (v) => (c.value = v === 'yes')} options={[{ value: 'yes', label: 'Yes' }, { value: 'no', label: 'No' }]} />
							{:else if k === 'calendar'}
								<Select aria-label="Calendar" bind:value={() => String(c.value ?? ''), (v) => (c.value = v || null)} options={[{ value: '', label: "The ticket's SLA calendar" }, ...lk.calendars]} />
							{:else}
								<Input aria-label="Value" bind:value={() => String(c.value ?? ''), (v) => (c.value = v)} maxlength={500} placeholder={c.op === 'regex' ? 'e.g. (?i)backup (failed|error)' : c.op === 'matches' ? 'e.g. *invoice*' : ''} />
							{/if}
						</div>
						<IconButton icon={Trash2} size="sm" variant="danger-ghost" label="Remove condition" onclick={() => group.items.splice(i, 1)} />
					</div>
				{/if}
			</li>
		{/each}
	</ul>
	<div class="flex flex-wrap gap-2">
		<Button size="sm" icon={Plus} onclick={() => group.items.push(blank('priority'))}>Condition</Button>
		{#if depth < 3}
			<Button size="sm" icon={FolderPlus} onclick={() => group.items.push({ match: 'any', items: [blank('priority')] })}>Group</Button>
		{/if}
	</div>
</div>
