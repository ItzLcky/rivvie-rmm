<script lang="ts">
	import { BellOff, Frown, Smile, X } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { ago, cx, datetime } from '#lib/format.js';
	import { categoriesFor, categoryPath, fromLocalInput, hm, snoozePresets, toLocalInput } from '#lib/servicedesk/core.svelte.js';
	import { levels, priorities, sourceLabels } from '#lib/servicedesk/tickets.svelte.js';
	import { fieldText } from '#lib/servicedesk/workspace.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { TicketDetail, TicketFieldValue, TicketMeta } from '#lib/types.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import Field from '#lib/ui/Field.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Select from '#lib/ui/Select.svelte';
	import TagChip from '#lib/components/tags/TagChip.svelte';
	import CustomFieldInput from './CustomFieldInput.svelte';

	/**
	 * The ticket's properties (the right column): classification, people, dates, tags and custom
	 * fields, each saved on its own as it changes; then the record (source, times, survey).
	 * Read-only for people who can't edit.
	 */
	let {
		t,
		meta,
		tech,
		onpatch,
		onchange
	}: {
		t: TicketDetail;
		meta: TicketMeta | null;
		tech: boolean;
		onpatch: (body: Record<string, unknown>, done?: string) => void;
		/** After a change made here without `onpatch` (resources, tags, custom fields). */
		onchange: () => unknown;
	} = $props();

	const editable = $derived(tech && !t.merged_into);
	const techs = $derived((meta?.technicians ?? []).filter((x) => !x.client_ids || (t.client_id && x.client_ids.includes(t.client_id))));

	// Category: one picker per level, each showing the children of the level above.
	const usable = $derived(categoriesFor(meta?.categories ?? [], t.board_id, t.category_id));
	const path = $derived(categoryPath(meta?.categories ?? [], t.category_id));
	const levelsOf = $derived(
		[null, ...path].slice(0, 3).map((parent, i) => ({ parent, value: path[i] ?? '', options: usable.filter((c) => c.parent_id === parent) })).filter((l) => l.options.length)
	);
	function pickCategory(level: number, id: string) {
		// Clearing a level keeps the levels above it.
		onpatch({ category_id: id || (level ? path[level - 1] : null) });
	}

	function snooze(v: string) {
		if (v === 'off') onpatch({ follow_up_at: null }, 'Snooze cleared.');
		else {
			const p = snoozePresets().find((x) => x.value === v);
			if (p) onpatch({ follow_up_at: p.at.toISOString() }, `Snoozed until ${datetime(p.at.toISOString())}.`);
		}
	}

	let estimate = $state('');
	$effect(() => {
		estimate = t.estimated_minutes === null ? '' : String(Math.round((t.estimated_minutes / 60) * 100) / 100);
	});
	function saveEstimate() {
		const h = estimate.trim() === '' ? null : Math.round(Number(estimate) * 60);
		if (h !== t.estimated_minutes && (h === null || Number.isFinite(h))) onpatch({ estimated_minutes: h });
	}

	async function setResources(ids: string[]) {
		if (await attempt(() => api.put(`/tickets/${t.id}/assignees`, { user_ids: ids }))) onchange();
	}
	async function setTags(ids: string[]) {
		if (await attempt(() => api.put(`/tickets/${t.id}/tags`, { tag_ids: ids }))) onchange();
	}
	async function setField(f: TicketFieldValue, v: unknown) {
		if (await attempt(() => api.put(`/tickets/${t.id}/fields`, { values: { [f.name]: v } }), `${f.label} saved.`)) onchange();
	}
	const requiredHint = (f: TicketFieldValue) => (f.required_on === 'create' ? 'Required' : f.required_on === 'resolve' ? 'Required to resolve' : undefined);
</script>

<section class="card p-4" aria-labelledby="props-h">
	<h2 id="props-h" class="panel-title mb-3">Properties</h2>
	{#if editable}
		<div class="space-y-3">
			<div class="grid grid-cols-2 gap-3">
				<Field label="Board" id="tp-board">
					<Select id="tp-board" class="w-full" value={t.board_id} onchange={(e) => onpatch({ board_id: e.currentTarget.value }, 'Moved.')} options={(meta?.boards ?? []).filter((b) => !b.archived || b.id === t.board_id).map((b) => ({ value: b.id, label: b.name }))} />
				</Field>
				<Field label="Type" id="tp-type">
					<Select id="tp-type" class="w-full" value={t.type_id ?? ''} onchange={(e) => onpatch({ type_id: e.currentTarget.value || null })} options={[{ value: '', label: 'None' }, ...(meta?.types ?? []).filter((x) => !x.archived || x.id === t.type_id).map((x) => ({ value: x.id, label: x.name }))]} />
				</Field>
			</div>
			{#if levelsOf.length}
				<fieldset class="space-y-2">
					<legend class="label">Category</legend>
					{#each levelsOf as l, i (`${i}:${l.parent}`)}
						<Select
							aria-label={['Category', 'Subcategory', 'Item'][i]}
							class="w-full"
							value={l.value}
							onchange={(e) => pickCategory(i, e.currentTarget.value)}
							options={[{ value: '', label: i ? 'Any' : 'None' }, ...l.options.map((c) => ({ value: c.id, label: c.archived ? `${c.name} (archived)` : c.name }))]}
						/>
					{/each}
				</fieldset>
			{/if}
			<Field label="Priority" id="tp-priority" hint={t.impact && t.urgency ? 'Set from impact and urgency; you can override it.' : undefined}>
				<Select id="tp-priority" class="w-full" value={t.priority} onchange={(e) => onpatch({ priority: Number(e.currentTarget.value) })} options={priorities.map((p) => ({ value: p.value, label: p.label }))} />
			</Field>
			<div class="grid grid-cols-2 gap-3">
				<Field label="Impact" id="tp-impact">
					<Select id="tp-impact" class="w-full" value={t.impact ?? ''} onchange={(e) => onpatch({ impact: e.currentTarget.value ? Number(e.currentTarget.value) : null })} options={[{ value: '', label: '–' }, ...levels.map((l) => ({ value: l.value, label: l.label }))]} />
				</Field>
				<Field label="Urgency" id="tp-urgency">
					<Select id="tp-urgency" class="w-full" value={t.urgency ?? ''} onchange={(e) => onpatch({ urgency: e.currentTarget.value ? Number(e.currentTarget.value) : null })} options={[{ value: '', label: '–' }, ...levels.map((l) => ({ value: l.value, label: l.label }))]} />
				</Field>
			</div>
			<div class="grid grid-cols-2 gap-3">
				<Field label="Owner" id="tp-assignee">
					<Select id="tp-assignee" class="w-full" value={t.assignee_id ?? ''} onchange={(e) => onpatch({ assignee_id: e.currentTarget.value || null })} options={[{ value: '', label: 'Unassigned' }, ...techs.map((x) => ({ value: x.id, label: x.name }))]} />
				</Field>
				<Field label="Team" id="tp-team">
					<Select id="tp-team" class="w-full" value={t.team_id ?? ''} onchange={(e) => onpatch({ team_id: e.currentTarget.value || null })} options={[{ value: '', label: 'No team' }, ...(meta?.teams ?? []).map((x) => ({ value: x.id, label: x.name }))]} />
				</Field>
			</div>
			<Field label="Resources" id="tp-resources" hint="Technicians working it besides the owner.">
				{#if t.resources.length}
					<ul class="mb-2 flex flex-wrap gap-1.5">
						{#each t.resources as r (r.id)}
							<li class="bg-sunken border-border inline-flex h-7 items-center gap-1 rounded-md border pr-1 pl-2 text-xs">
								{r.name}<IconButton size="sm" icon={X} label="Remove {r.name}" class="size-5" onclick={() => setResources(t.resources.filter((x) => x.id !== r.id).map((x) => x.id))} />
							</li>
						{/each}
					</ul>
				{/if}
				{#key t.resources.length}
					<Combobox
						id="tp-resources"
						value=""
						placeholder="Add a technician…"
						items={techs.filter((x) => x.id !== t.assignee_id && !t.resources.some((r) => r.id === x.id)).map((x) => ({ value: x.id, label: x.name }))}
						onchange={(v) => v && setResources([...t.resources.map((x) => x.id), v])}
					/>
				{/key}
			</Field>
			<div class="grid grid-cols-2 gap-3">
				<Field label="Due" id="tp-due">
					<Input id="tp-due" type="datetime-local" value={toLocalInput(t.due_at)} onchange={(e) => onpatch({ due_at: fromLocalInput(e.currentTarget.value) })} />
				</Field>
				<Field label="Estimate (hours)" id="tp-estimate">
					<Input id="tp-estimate" type="number" min="0" step="0.25" bind:value={estimate} onchange={saveEstimate} />
				</Field>
			</div>
			<Field label="Follow-up" id="tp-snooze" hint={t.snoozed ? `Snoozed until ${datetime(t.follow_up_at)}` : t.follow_up_at ? `Due ${ago(t.follow_up_at)}` : 'Hide it from the open views until then.'}>
				<div class="flex gap-2">
					<Select
						id="tp-snooze"
						class="min-w-0 flex-1"
						value=""
						onchange={(e) => {
							snooze(e.currentTarget.value);
							e.currentTarget.value = '';
						}}
						options={[{ value: '', label: t.snoozed ? 'Snoozed' : 'Snooze…' }, ...snoozePresets().map((p) => ({ value: p.value, label: p.label })), ...(t.follow_up_at ? [{ value: 'off', label: 'Clear' }] : [])]}
					/>
					<Input aria-label="Follow up at" type="datetime-local" class="min-w-0 flex-1" value={toLocalInput(t.follow_up_at)} onchange={(e) => onpatch({ follow_up_at: fromLocalInput(e.currentTarget.value) })} />
				</div>
			</Field>
			<Field label="Tags" id="tp-tags">
				{#if t.tags.length}
					<ul class="mb-2 flex flex-wrap items-center gap-1.5">
						{#each t.tags as g (g.id)}
							<li class="inline-flex items-center gap-0.5"><TagChip name={g.name} color={g.color as never} /><IconButton size="sm" icon={X} label="Remove the tag {g.name}" class="size-5" onclick={() => setTags(t.tags.filter((x) => x.id !== g.id).map((x) => x.id))} /></li>
						{/each}
					</ul>
				{/if}
				{#key t.tags.length}
					<Combobox
						id="tp-tags"
						value=""
						placeholder={meta?.tags?.length ? 'Add a tag…' : 'No tags yet (Settings → Fields & tags)'}
						disabled={!meta?.tags?.length}
						items={(meta?.tags ?? []).filter((g) => !t.tags.some((x) => x.id === g.id)).map((g) => ({ value: g.id, label: g.name }))}
						onchange={(v) => v && setTags([...t.tags.map((x) => x.id), v])}
					/>
				{/key}
			</Field>
			{#if t.custom_fields.length}
				<div class="border-border space-y-3 border-t pt-3">
					{#each t.custom_fields as f (f.field_id)}
						<Field label={f.label} id="tp-cf-{f.name}" required={f.applies && f.required_on !== 'never'} hint={!f.applies ? "Doesn't apply to this board or type any more." : f.description || requiredHint(f)}>
							<CustomFieldInput id="tp-cf-{f.name}" kind={f.kind} options={f.options} value={f.value} onchange={(v) => setField(f, v)} />
						</Field>
					{/each}
				</div>
			{/if}
		</div>
	{:else}
		<dl class="dl">
			<dt>Board</dt><dd>{t.board_name}</dd>
			{#if t.type_name}<dt>Type</dt><dd>{t.type_name}</dd>{/if}
			{#if t.category_name}<dt>Category</dt><dd>{t.category_name}</dd>{/if}
			<dt>Owner</dt><dd>{t.assignee_name ?? 'Unassigned'}</dd>
			{#if t.resources.length}<dt>Resources</dt><dd>{t.resources.map((r) => r.name).join(', ')}</dd>{/if}
			{#if t.team_name}<dt>Team</dt><dd>{t.team_name}</dd>{/if}
			{#if t.due_at}<dt>Due</dt><dd>{datetime(t.due_at)}</dd>{/if}
			{#if t.estimated_minutes !== null}<dt>Estimate</dt><dd>{hm(t.estimated_minutes)}</dd>{/if}
			{#if t.tags.length}<dt>Tags</dt><dd class="flex flex-wrap gap-1">{#each t.tags as g (g.id)}<TagChip name={g.name} color={g.color as never} />{/each}</dd>{/if}
			{#each t.custom_fields as f (f.field_id)}<dt>{f.label}</dt><dd>{fieldText(f.kind, f.value)}</dd>{/each}
		</dl>
	{/if}

	<dl class={cx('dl border-border mt-4 border-t pt-3 text-xs')}>
		{#if t.snoozed}<dt>Snoozed</dt><dd><span class="inline-flex items-center gap-1"><BellOff class="size-3.5" aria-hidden="true" />until {datetime(t.follow_up_at)}</span></dd>{/if}
		<dt>Source</dt><dd>{sourceLabels[t.source] ?? t.source}{#if t.alert_reopens}<span class="text-muted block">alert came back {t.alert_reopens}×</span>{/if}</dd>
		<dt>Opened</dt><dd>{datetime(t.created_at)}</dd>
		<dt>Updated</dt><dd>{ago(t.updated_at)}</dd>
		<dt>First reply</dt><dd>{t.first_response_at ? datetime(t.first_response_at) : '–'}</dd>
		{#if t.resolved_at}<dt>Resolved</dt><dd>{datetime(t.resolved_at)}</dd>{/if}
		{#if t.closed_at}<dt>Closed</dt><dd>{datetime(t.closed_at)}</dd>{/if}
		{#if t.reopens}<dt>Reopened</dt><dd>{t.reopens}×</dd>{/if}
		{#if t.csat}
			<dt>Survey</dt>
			<dd>
				{#if t.csat.rating}
					<Badge tone={t.csat.rating === 'good' ? 'success' : 'danger'} icon={t.csat.rating === 'good' ? Smile : Frown}>{t.csat.rating === 'good' ? 'Good' : 'Bad'}</Badge>
					{#if t.csat.comment}<span class="text-muted block break-words">“{t.csat.comment}”</span>{/if}
				{:else}
					<span class="text-muted">Sent {ago(t.csat.sent_at)}, no answer yet</span>
				{/if}
			</dd>
		{/if}
	</dl>
</section>
