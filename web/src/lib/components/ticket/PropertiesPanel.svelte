<script lang="ts">
	import { Frown, Smile } from '@lucide/svelte';
	import { ago, cx, datetime } from '#lib/format.js';
	import { clients } from '#lib/scope.svelte.js';
	import { categoryOf, levels, priorities, sourceLabels } from '#lib/servicedesk/tickets.svelte.js';
	import { session } from '#lib/session.svelte.js';
	import type { Contact, TicketDetail, TicketMeta } from '#lib/types.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Select from '#lib/ui/Select.svelte';

	/** The ticket's fields: editable for technicians, read-only otherwise. */
	let { t, meta, tech, contacts, onpatch }: { t: TicketDetail; meta: TicketMeta | null; tech: boolean; contacts: Contact[]; onpatch: (body: Record<string, unknown>, done?: string) => void } = $props();

	const statusCat = $derived(categoryOf(t.status_category));
	const techs = $derived((meta?.technicians ?? []).filter((x) => !x.client_ids || (t.client_id && x.client_ids.includes(t.client_id))));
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
		</div>
	{/if}
	<dl class={cx('dl', tech && !t.merged_into && 'border-border mt-4 border-t pt-3')}>
		{#if !tech || t.merged_into}
			<dt>Client</dt><dd>{#if t.client_id}<a class="link" href="/clients/{t.client_id}">{t.client_name}</a>{:else}Triage{/if}</dd>
			<dt>Contact</dt><dd>{t.contact_name ?? '–'}</dd>
			<dt>Assignee</dt><dd>{t.assignee_name ?? 'Unassigned'}</dd>
			<dt>Board</dt><dd>{t.board_name}</dd>
		{/if}
		{#if t.contact_email || t.requester_email}<dt>Email</dt><dd class="break-all">{t.contact_email || t.requester_email}</dd>{/if}
		<dt>Status</dt><dd>{t.status_name} <span class="text-muted text-xs">({statusCat.label})</span></dd>
		<dt>Source</dt><dd>{sourceLabels[t.source] ?? t.source}{#if t.alert_reopens}<span class="text-muted block text-xs">alert came back {t.alert_reopens}×</span>{/if}</dd>
		<dt>Opened</dt><dd>{datetime(t.created_at)}</dd>
		<dt>First reply</dt><dd>{t.first_response_at ? datetime(t.first_response_at) : '–'}</dd>
		{#if t.resolved_at}<dt>Resolved</dt><dd>{datetime(t.resolved_at)}</dd>{/if}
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
