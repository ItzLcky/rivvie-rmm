<script lang="ts">
	import { ArrowDown, ArrowUp, FlaskConical, History, Pencil, Plus, Trash2, Workflow } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { ago, datetime, plural } from '#lib/format.js';
	import { resource } from '#lib/resource.svelte.js';
	import { actionDefs, actionLabel, changeFieldLabels, newAction, timeLabels, triggerLabels } from '#lib/servicedesk/rules.js';
	import { ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { attempt, toast } from '#lib/toast.svelte.js';
	import type { RuleAction, RuleGroup, RuleRun, RuleTimeKind, RuleTrigger, TicketRule } from '#lib/types.js';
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
	import Textarea from '#lib/ui/Textarea.svelte';
	import ServiceDeskNav from '../ServiceDeskNav.svelte';
	import ActionRow from './ActionRow.svelte';
	import ConditionGroup from './ConditionGroup.svelte';
	import { loadLookups, type Lookups } from './lookups.js';
	import PickMany from './PickMany.svelte';

	const rules = resource(() => api.get<TicketRule[]>('/ticket-rules'));
	const lookups = resource(loadLookups);
	const triggers = Object.keys(triggerLabels) as RuleTrigger[];

	type Draft = {
		id: string | null; name: string; description: string; enabled: boolean; trigger: RuleTrigger; stop: boolean; board_ids: string[];
		fields: string[]; time: { kind: RuleTimeKind; amount: number; unit: 'minutes' | 'hours' | 'days'; percent: number; business: boolean; calendar_id: string };
		conditions: RuleGroup; actions: RuleAction[];
	};
	let draft = $state<Draft | null>(null);
	let saving = $state(false);
	let testing = $state(false);
	let tested = $state<{ checked: number; matched: { id: string; number: number; subject: string }[] } | null>(null);
	let adding = $state('');

	const units = { minutes: 1, hours: 60, days: 1440 };
	function split(mins: number): { amount: number; unit: 'minutes' | 'hours' | 'days' } {
		if (mins && mins % 1440 === 0) return { amount: mins / 1440, unit: 'days' };
		if (mins && mins % 60 === 0) return { amount: mins / 60, unit: 'hours' };
		return { amount: mins || 15, unit: 'minutes' };
	}

	function edit(r?: TicketRule) {
		tested = null;
		adding = '';
		const cfg = r?.trigger_config ?? {};
		draft = {
			id: r?.id ?? null,
			name: r?.name ?? '',
			description: r?.description ?? '',
			enabled: r?.enabled ?? true,
			trigger: r?.trigger ?? 'created',
			stop: r?.stop ?? false,
			board_ids: [...(r?.board_ids ?? [])],
			fields: [...(cfg.fields ?? [])],
			time: { kind: cfg.kind ?? 'in_status', ...split(cfg.minutes ?? 60), percent: cfg.percent ?? 75, business: cfg.business ?? false, calendar_id: cfg.calendar_id ?? '' },
			conditions: structuredClone($state.snapshot(r?.conditions) ?? { match: 'all', items: [] }),
			actions: structuredClone($state.snapshot(r?.actions) ?? [])
		};
	}

	function body(d: Draft) {
		const trigger_config =
			d.trigger === 'time'
				? { kind: d.time.kind, minutes: d.time.amount * units[d.time.unit], percent: d.time.percent, business: d.time.business, calendar_id: d.time.calendar_id || null }
				: d.trigger === 'updated'
					? { fields: d.fields }
					: {};
		return { name: d.name, description: d.description, enabled: d.enabled, trigger: d.trigger, trigger_config, conditions: d.conditions, actions: d.actions, stop: d.stop, board_ids: d.board_ids };
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		const d = draft!;
		saving = true;
		const ok = await attempt(() => (d.id ? api.put(`/ticket-rules/${d.id}`, body(d)) : api.post('/ticket-rules', body(d))), `${d.name} saved.`);
		saving = false;
		if (ok) {
			draft = null;
			rules.reload();
		}
	}

	async function test() {
		testing = true;
		try {
			tested = await api.post('/ticket-rules/dry-run', body(draft!));
		} catch (e) {
			toast.error(e instanceof Error ? e.message : String(e));
		} finally {
			testing = false;
		}
	}

	async function toggle(r: TicketRule, on: boolean) {
		const b = { name: r.name, description: r.description, enabled: on, trigger: r.trigger, trigger_config: r.trigger_config, conditions: r.conditions, actions: r.actions, stop: r.stop, board_ids: r.board_ids };
		if (await attempt(() => api.put(`/ticket-rules/${r.id}`, b), `${r.name} ${on ? 'turned on' : 'turned off'}.`)) rules.reload();
	}
	async function move(list: TicketRule[], i: number, by: number) {
		const ids = list.map((r) => r.id);
		[ids[i], ids[i + by]] = [ids[i + by], ids[i]];
		if (await attempt(() => api.put('/ticket-rules/order', { ids }))) rules.reload();
	}
	async function remove(r: TicketRule) {
		const ok = await confirmAction({ title: `Delete ${r.name}?`, message: 'What it already did stays on the tickets. Its run log goes.', confirmLabel: 'Delete rule', danger: true });
		if (ok && (await attempt(() => api.del(`/ticket-rules/${r.id}`), `${r.name} deleted.`))) rules.reload();
	}

	let runsOf = $state<TicketRule | null>(null);
	const runs = resource(() => (runsOf ? api.get<RuleRun[]>(`/ticket-rules/${runsOf.id}/runs`) : Promise.resolve([] as RuleRun[])));
	$effect(() => {
		if (runsOf) runs.reload();
	});

	function summary(r: TicketRule, lk: Lookups | undefined): string {
		const parts: string[] = [];
		if (r.trigger === 'time' && r.trigger_config.kind) {
			const kind = r.trigger_config.kind;
			if (kind === 'sla_percent') parts.push(`${timeLabels[kind]} ${r.trigger_config.percent ?? 0} %`);
			else {
				const s = split(r.trigger_config.minutes ?? 0);
				parts.push(`${timeLabels[kind]} ${plural(s.amount, s.unit.replace(/s$/, ''))}${r.trigger_config.business ? ' (business hours)' : ''}`);
			}
		}
		if (r.trigger === 'updated' && r.trigger_config.fields?.length) parts.push(`when ${r.trigger_config.fields.map((f) => changeFieldLabels[f] ?? f).join(', ')} change`);
		if (r.board_ids.length) parts.push(r.board_ids.map((b) => lk?.boards.find((x) => x.value === b)?.label ?? 'Removed board').join(', '));
		const n = countConditions(r.conditions);
		if (n) parts.push(plural(n, 'condition'));
		parts.push(r.actions.map((a) => actionLabel(a.type)).join(', ') || 'No actions');
		return parts.join(' · ');
	}
	const countConditions = (g: RuleGroup): number => g.items.reduce((n, i) => n + ('items' in i ? countConditions(i) : 1), 0);
</script>

<ServiceDeskNav />
<div class="max-w-4xl space-y-5">
	<section class="card" aria-labelledby="rules-h">
		<header class="border-border flex flex-wrap items-center justify-between gap-3 border-b px-5 py-3">
			<div>
				<h2 id="rules-h" class="font-semibold">Ticket rules</h2>
				<p class="text-muted text-xs">When something happens to a ticket and the conditions hold, the rule acts. Rules run in order; what they do is noted on the ticket.</p>
			</div>
			<Button variant="primary" icon={Plus} onclick={() => edit()}>Add rule</Button>
		</header>
		<Async res={rules} compact>
			{#snippet children(list)}
				{#if list.length}
					{#each triggers.filter((t) => list.some((r) => r.trigger === t)) as t (t)}
						{@const group = list.filter((r) => r.trigger === t)}
						<h3 class="text-muted bg-sunken border-border border-b px-5 py-1.5 text-xs font-medium tracking-wide uppercase">{triggerLabels[t]}</h3>
						<ul class="divide-border divide-y">
							{#each group as r, i (r.id)}
								<li class="flex flex-wrap items-center gap-3 px-5 py-3 text-sm sm:flex-nowrap">
									<Switch checked={r.enabled} label="{r.name} on" onchange={(on) => toggle(r, on)} />
									<div class="min-w-0 flex-1">
										<div class="flex flex-wrap items-center gap-2 font-medium">
											{r.name}
											{#if r.stop}<Badge tone="neutral">Stops later rules</Badge>{/if}
											{#if r.failures}<Badge tone="danger">{plural(r.failures, 'failure')}</Badge>{/if}
										</div>
										<div class="text-muted truncate text-xs">{summary(r, lookups.data)}</div>
										<div class="text-muted text-xs">{r.last_run_at ? `Ran ${plural(r.runs, 'time')} in 30 days, last ${ago(r.last_run_at)}` : 'Not run yet'}</div>
									</div>
									<div class="flex items-center gap-1">
										<IconButton icon={ArrowUp} size="sm" label="Move {r.name} up" disabled={i === 0} onclick={() => move(group, i, -1)} />
										<IconButton icon={ArrowDown} size="sm" label="Move {r.name} down" disabled={i === group.length - 1} onclick={() => move(group, i, 1)} />
										<IconButton icon={History} size="sm" label="What {r.name} did" onclick={() => (runsOf = r)} />
										<IconButton icon={Pencil} size="sm" label="Edit {r.name}" onclick={() => edit(r)} />
										<IconButton icon={Trash2} size="sm" variant="danger-ghost" label="Delete {r.name}" onclick={() => remove(r)} />
									</div>
								</li>
							{/each}
						</ul>
					{/each}
				{:else}
					<EmptyState compact icon={Workflow} title="No rules" description="For example: route backup alerts to their board, or tell the team about a P1 nobody has picked up." />
				{/if}
			{/snippet}
		</Async>
	</section>
</div>

{#if draft}
	{@const d = draft}
	<Modal size="lg" title={d.id ? `Edit ${d.name}` : 'Add rule'} onclose={() => (draft = null)}>
		{#if lookups.data}
			{@const lk = lookups.data}
			<form id="rule-form" class="space-y-5" onsubmit={save}>
				<div class="grid gap-4 sm:grid-cols-[1fr_auto] sm:items-end">
					<Field label="Name" id="rule-name" required><Input id="rule-name" bind:value={d.name} required maxlength={120} /></Field>
					<Switch checked={d.enabled} onchange={(on) => (d.enabled = on)}>On</Switch>
				</div>
				<Field label="Description" id="rule-desc"><Textarea id="rule-desc" rows={2} maxlength={1000} bind:value={d.description} /></Field>

				<fieldset class="space-y-3">
					<legend class="label">When</legend>
					<Select id="rule-trigger" aria-label="Trigger" bind:value={d.trigger} options={triggers.map((t) => ({ value: t, label: triggerLabels[t] }))} />
					{#if d.trigger === 'time'}
						<div class="flex flex-col gap-2 sm:flex-row sm:flex-wrap sm:items-center">
							<Select class="sm:w-64" aria-label="Clock" bind:value={d.time.kind} options={(Object.keys(timeLabels) as RuleTimeKind[]).map((k) => ({ value: k, label: timeLabels[k] }))} />
							{#if d.time.kind === 'sla_percent'}
								<label class="flex items-center gap-2 text-sm"><Input class="w-20" type="number" min={1} max={100} aria-label="Percent" bind:value={d.time.percent} /> %</label>
							{:else}
								<Input class="sm:w-24" type="number" min={d.time.kind === 'due_in' ? 0 : 1} aria-label="Amount" bind:value={d.time.amount} />
								<Select class="sm:w-32" aria-label="Unit" bind:value={d.time.unit} options={[{ value: 'minutes', label: 'minutes' }, { value: 'hours', label: 'hours' }, { value: 'days', label: 'days' }]} />
								{#if d.time.kind !== 'due_in'}
									<Checkbox checked={d.time.business} onchange={(on: boolean) => (d.time.business = on)}>Business hours only</Checkbox>
								{/if}
							{/if}
						</div>
						{#if d.time.business && d.time.kind !== 'due_in' && d.time.kind !== 'sla_percent'}
							<Field label="Calendar" id="rule-cal">
								<Select id="rule-cal" bind:value={d.time.calendar_id} options={[{ value: '', label: "The ticket's SLA calendar" }, ...lk.calendars]} />
							</Field>
						{/if}
						<p class="text-muted text-xs">Checked every minute on open tickets. It acts once each time the clock starts again.</p>
					{:else if d.trigger === 'updated'}
						<fieldset>
							<legend class="text-muted mb-1.5 text-xs">Only when these change (none ticked: any change)</legend>
							<div class="grid grid-cols-2 gap-1.5 sm:grid-cols-4">
								{#each Object.entries(changeFieldLabels) as [f, label] (f)}
									<Checkbox checked={d.fields.includes(f)} onchange={(on: boolean) => (d.fields = on ? [...d.fields, f] : d.fields.filter((x) => x !== f))}>{label}</Checkbox>
								{/each}
							</div>
						</fieldset>
					{:else if d.trigger === 'email_received'}
						<p class="text-muted text-xs">Runs before the mail becomes a ticket or a reply: drop it, file it to triage, or act on the ticket it lands on.</p>
					{/if}
					<Field label="Boards" id="rule-boards" hint="Leave empty for every board.">
						<PickMany id="rule-boards" label="Boards" placeholder="All boards" items={lk.boards} bind:value={d.board_ids} />
					</Field>
				</fieldset>

				<fieldset class="space-y-2">
					<legend class="label">If</legend>
					<ConditionGroup bind:group={d.conditions} {lk} />
				</fieldset>

				<fieldset class="space-y-2">
					<legend class="label">Then</legend>
					{#each d.actions as _, i (i)}
						<ActionRow
							bind:action={d.actions[i]}
							{lk}
							idp="act-{i}"
							first={i === 0}
							last={i === d.actions.length - 1}
							onmove={(by) => ([d.actions[i], d.actions[i + by]] = [d.actions[i + by], d.actions[i]])}
							onremove={() => d.actions.splice(i, 1)}
						/>
					{/each}
					<div class="flex flex-wrap items-center gap-2">
						<Select
							class="w-auto"
							aria-label="Add an action"
							bind:value={() => adding, (v) => {
								if (v) d.actions.push(newAction(v));
								adding = '';
							}}
							options={[{ value: '', label: 'Add an action…' }, ...actionDefs.filter((a) => !a.emailOnly || d.trigger === 'email_received').map((a) => ({ value: a.type, label: a.label }))]}
						/>
					</div>
					<Checkbox checked={d.stop} onchange={(on: boolean) => (d.stop = on)}>When this rule acts, skip the rules after it</Checkbox>
				</fieldset>

				{#if tested}
					<div class="bg-sunken rounded-md p-3 text-sm" role="status">
						<p class="font-medium">{tested.matched.length ? `${plural(tested.matched.length, 'ticket')} of the last ${tested.checked} would match now.` : `None of the last ${tested.checked} tickets would match now.`}</p>
						{#if tested.matched.length}
							<ul class="mt-1 max-h-40 space-y-0.5 overflow-y-auto">
								{#each tested.matched.slice(0, 50) as t (t.id)}
									<li><a class="link" href="/tickets/{t.id}" target="_blank" rel="noopener">{ticketNumber(t.number)}</a> {t.subject}</li>
								{/each}
							</ul>
						{/if}
					</div>
				{/if}
			</form>
		{:else}
			<p class="text-muted text-sm" role="status">Loading…</p>
		{/if}
		{#snippet footer()}
			<Button class="mr-auto" icon={FlaskConical} loading={testing} disabled={!d.actions.length} onclick={test}><span class="sm:hidden">Test</span><span class="hidden sm:inline">Test on recent tickets</span></Button>
			<Button onclick={() => (draft = null)}>Cancel</Button>
			<Button variant="primary" type="submit" form="rule-form" loading={saving}>Save</Button>
		{/snippet}
	</Modal>
{/if}

{#if runsOf}
	<Modal size="lg" title="What {runsOf.name} did" description="The last 100 runs in 30 days." onclose={() => (runsOf = null)}>
		<Async res={runs} compact>
			{#snippet children(list)}
				{#if list.length}
					<ul class="divide-border divide-y text-sm">
						{#each list as r (r.id)}
							<li class="py-2">
								<div class="flex flex-wrap items-center gap-2">
									<Badge tone={r.ok ? 'success' : 'danger'}>{r.ok ? 'Done' : 'Failed'}</Badge>
									{#if r.ticket_id}<a class="link font-mono" href="/tickets/{r.ticket_id}">{ticketNumber(r.ticket_number ?? 0)}</a>{:else}<span class="text-muted">Mail, not filed</span>{/if}
									<span class="text-muted ml-auto text-xs" title={datetime(r.at)}>{ago(r.at)}</span>
								</div>
								{#if r.error}<p class="text-danger mt-1 text-xs">{r.error}</p>{/if}
								{#if r.did.length}<p class="text-muted mt-1 text-xs">{r.did.join(' · ')}</p>{:else if r.ok}<p class="text-muted mt-1 text-xs">Nothing needed changing.</p>{/if}
							</li>
						{/each}
					</ul>
				{:else}
					<EmptyState compact icon={History} title="Not run yet" description="Runs show here for 30 days." />
				{/if}
			{/snippet}
		</Async>
	</Modal>
{/if}
