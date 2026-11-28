<script lang="ts">
	import { BellOff, Eye, EyeOff, Frown, Smile, X } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { ago, cx, datetime } from '#lib/format.js';
	import { categoriesFor, categoryPath, fromLocalInput, hm, snoozePresets, toLocalInput } from '#lib/servicedesk/core.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';
	import { clients } from '#lib/scope.svelte.js';
	import { categoryOf, levels, priorities, sourceLabels } from '#lib/servicedesk/tickets.svelte.js';
	import { session } from '#lib/session.svelte.js';
	import type { Contact, TicketDetail, TicketMeta } from '#lib/types.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Select from '#lib/ui/Select.svelte';

	/** The ticket's fields: editable for technicians, read-only otherwise. */
	let {
		t,
		meta,
		tech,
		contacts,
		onpatch,
		onchange
	}: {
		t: TicketDetail;
		meta: TicketMeta | null;
		tech: boolean;
		contacts: Contact[];
		onpatch: (body: Record<string, unknown>, done?: string) => void;
		/** After a change made here without `onpatch` (resources, followers). */
		onchange: () => unknown;
	} = $props();

	const statusCat = $derived(categoryOf(t.status_category));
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

	let ccDraft = $state('');
	function addCc(e?: Event) {
		e?.preventDefault();
		const add = ccDraft.split(/[\s,;]+/).map((x) => x.trim()).filter(Boolean);
		if (!add.length) return;
		ccDraft = '';
		onpatch({ cc: [...t.cc, ...add] });
	}

	async function setResources(ids: string[]) {
		if (await attempt(() => api.put(`/tickets/${t.id}/assignees`, { user_ids: ids }))) onchange();
	}
	async function follow(on: boolean) {
		if (await attempt(() => (on ? api.post(`/tickets/${t.id}/follow`) : api.del(`/tickets/${t.id}/follow`)), on ? 'Following.' : 'Not following any more.')) onchange();
	}
</script>

<section class="card p-4" aria-labelledby="props-h">
	<h2 id="props-h" class="mb-3 panel-title">Details</h2>
	{#if tech && !t.merged_into}
		<div class="space-y-3">
			<Field label="Client" id="tp-client">
				{#key `${clients.list.length}:${t.client_id}`}
				<Combobox
					id="tp-client"
					value={t.client_id ?? ''}
					clearable={session.user?.client_ids === null}
					placeholder="Choose a client…"
					items={clients.list.map((c) => ({ value: c.id, label: c.name }))}
					onchange={(v) => v !== (t.client_id ?? '') && onpatch({ client_id: v || null })}
				/>
				{/key}
			</Field>
			<Field label="Contact" id="tp-contact">
				<Select
					id="tp-contact"
					class="w-full"
					value={t.contact_id ?? ''}
					disabled={!t.client_id}
					onchange={(e) => onpatch({ contact_id: e.currentTarget.value || null })}
					options={[{ value: '', label: 'No contact' }, ...contacts.map((c) => ({ value: c.id, label: c.name }))]}
				/>
			</Field>
			<div class="grid grid-cols-2 gap-3">
				<Field label="Priority" id="tp-priority">
					<Select id="tp-priority" class="w-full" value={t.priority} onchange={(e) => onpatch({ priority: Number(e.currentTarget.value) })} options={priorities.map((p) => ({ value: p.value, label: p.label }))} />
				</Field>
				<Field label="Assignee" id="tp-assignee">
					<Select id="tp-assignee" class="w-full" value={t.assignee_id ?? ''} onchange={(e) => onpatch({ assignee_id: e.currentTarget.value || null })} options={[{ value: '', label: 'Unassigned' }, ...techs.map((x) => ({ value: x.id, label: x.name }))]} />
				</Field>
				<Field label="Impact" id="tp-impact">
					<Select id="tp-impact" class="w-full" value={t.impact ?? ''} onchange={(e) => onpatch({ impact: e.currentTarget.value ? Number(e.currentTarget.value) : null })} options={[{ value: '', label: '–' }, ...levels.map((l) => ({ value: l.value, label: l.label }))]} />
				</Field>
				<Field label="Urgency" id="tp-urgency">
					<Select id="tp-urgency" class="w-full" value={t.urgency ?? ''} onchange={(e) => onpatch({ urgency: e.currentTarget.value ? Number(e.currentTarget.value) : null })} options={[{ value: '', label: '–' }, ...levels.map((l) => ({ value: l.value, label: l.label }))]} />
				</Field>
				<Field label="Board" id="tp-board">
					<Select id="tp-board" class="w-full" value={t.board_id} onchange={(e) => onpatch({ board_id: e.currentTarget.value }, 'Moved.')} options={(meta?.boards ?? []).map((b) => ({ value: b.id, label: b.name }))} />
				</Field>
				<Field label="Type" id="tp-type">
					<Select id="tp-type" class="w-full" value={t.type_id ?? ''} onchange={(e) => onpatch({ type_id: e.currentTarget.value || null })} options={[{ value: '', label: 'None' }, ...(meta?.types ?? []).map((x) => ({ value: x.id, label: x.name }))]} />
				</Field>
				{#if meta?.teams?.length}
					<Field label="Team" id="tp-team">
						<Select id="tp-team" class="w-full" value={t.team_id ?? ''} onchange={(e) => onpatch({ team_id: e.currentTarget.value || null })} options={[{ value: '', label: 'No team' }, ...meta.teams.map((x) => ({ value: x.id, label: x.name }))]} />
					</Field>
				{/if}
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
			<div class="grid grid-cols-2 gap-3">
				<Field label="Due" id="tp-due">
					<Input id="tp-due" type="datetime-local" value={toLocalInput(t.due_at)} onchange={(e) => onpatch({ due_at: fromLocalInput(e.currentTarget.value) })} />
				</Field>
				<Field label="Estimate (hours)" id="tp-estimate" hint={t.minutes_logged ? `${hm(t.minutes_logged)} logged` : undefined}>
					<Input id="tp-estimate" type="number" min="0" step="0.25" bind:value={estimate} onchange={saveEstimate} />
				</Field>
				<Field label="Billing" id="tp-billing">
					<Select
						id="tp-billing"
						class="w-full"
						value={t.billing}
						onchange={(e) => onpatch({ billing: e.currentTarget.value })}
						options={[{ value: 'default', label: 'As the work type says' }, { value: 'billable', label: 'Billable' }, { value: 'no_charge', label: 'No charge' }]}
					/>
				</Field>
				<Field label="Contract" id="tp-contract">
					<Select
						id="tp-contract"
						class="w-full"
						value={t.contract_id ?? ''}
						disabled={!t.client_id}
						onchange={(e) => onpatch({ contract_id: e.currentTarget.value || null })}
						options={[{ value: '', label: 'Decide at approval' }, ...t.contracts.map((c) => ({ value: c.id, label: c.name }))]}
					/>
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
			<Field label="Resources" id="tp-resources" hint="Technicians working it besides the assignee.">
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
			<Field label="CC" id="tp-cc" hint="Copied on replies to the client.">
				{#if t.cc.length}
					<ul class="mb-2 flex flex-wrap gap-1.5">
						{#each t.cc as a (a)}
							<li class="bg-sunken border-border inline-flex h-7 max-w-full items-center gap-1 rounded-md border pr-1 pl-2 text-xs">
								<span class="truncate">{a}</span><IconButton size="sm" icon={X} label="Remove {a}" class="size-5" onclick={() => onpatch({ cc: t.cc.filter((x) => x !== a) })} />
							</li>
						{/each}
					</ul>
				{/if}
				<form class="flex gap-2" onsubmit={addCc}>
					<Input id="tp-cc" type="text" class="min-w-0 flex-1" bind:value={ccDraft} placeholder="name@example.com" autocomplete="off" />
					<Button type="submit" disabled={!ccDraft.trim()}>Add</Button>
				</form>
			</Field>
		</div>
	{/if}
	{#if tech}
		<div class={cx('flex flex-wrap items-center gap-2 text-sm', !t.merged_into && 'border-border mt-4 border-t pt-3')}>
			<span class="text-muted min-w-0 flex-1 text-xs">
				{#if t.followers.length}Followed by {t.followers.map((f) => f.name).join(', ')}{:else}No followers{/if}
			</span>
			{#if t.following}
				<Button size="sm" icon={EyeOff} onclick={() => follow(false)}>Unfollow</Button>
			{:else}
				<Button size="sm" icon={Eye} onclick={() => follow(true)}>Follow</Button>
			{/if}
		</div>
	{/if}
	<dl class={cx('dl', tech && !t.merged_into && 'border-border mt-4 border-t pt-3')}>
		{#if !tech || t.merged_into}
			<dt>Client</dt><dd>{#if t.client_id}<a class="link" href="/clients/{t.client_id}">{t.client_name}</a>{:else}Triage{/if}</dd>
			<dt>Contact</dt><dd>{t.contact_name ?? '–'}</dd>
			<dt>Assignee</dt><dd>{t.assignee_name ?? 'Unassigned'}</dd>
			{#if t.resources.length}<dt>Resources</dt><dd>{t.resources.map((r) => r.name).join(', ')}</dd>{/if}
			<dt>Board</dt><dd>{t.board_name}</dd>
			{#if t.category_name}<dt>Category</dt><dd>{t.category_name}</dd>{/if}
			{#if t.due_at}<dt>Due</dt><dd>{datetime(t.due_at)}</dd>{/if}
			{#if t.estimated_minutes !== null}<dt>Estimate</dt><dd>{hm(t.estimated_minutes)}</dd>{/if}
		{/if}
		{#if t.snoozed}<dt>Snoozed</dt><dd><span class="inline-flex items-center gap-1"><BellOff class="size-3.5" aria-hidden="true" />until {datetime(t.follow_up_at)}</span></dd>{/if}
		{#if t.contact_email || t.requester_email}<dt>Email</dt><dd class="break-all">{t.contact_email || t.requester_email}</dd>{/if}
		<dt>Status</dt><dd>{t.status_name} <span class="text-muted text-xs">({statusCat.label})</span></dd>
		<dt>Source</dt><dd>{sourceLabels[t.source] ?? t.source}{#if t.alert_reopens}<span class="text-muted block text-xs">alert came back {t.alert_reopens}×</span>{/if}</dd>
		<dt>Opened</dt><dd>{datetime(t.created_at)}</dd>
		<dt>First reply</dt><dd>{t.first_response_at ? datetime(t.first_response_at) : '–'}</dd>
		{#if t.resolved_at}<dt>Resolved</dt><dd>{datetime(t.resolved_at)}</dd>{/if}
		{#if t.reopens}<dt>Reopened</dt><dd>{t.reopens}×</dd>{/if}
		{#if t.csat}
			<dt>Survey</dt>
			<dd>
				{#if t.csat.rating}
					<Badge tone={t.csat.rating === 'good' ? 'success' : 'danger'} icon={t.csat.rating === 'good' ? Smile : Frown}>{t.csat.rating === 'good' ? 'Good' : 'Bad'}</Badge>
					{#if t.csat.comment}<span class="text-muted block text-xs break-words">“{t.csat.comment}”</span>{/if}
				{:else}
					<span class="text-muted text-xs">Sent {ago(t.csat.sent_at)}, no answer yet</span>
				{/if}
			</dd>
		{/if}
	</dl>
</section>
