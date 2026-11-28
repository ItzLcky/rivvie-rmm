<script lang="ts">
	import { untrack } from 'svelte';
	import { api } from '#lib/api.js';
	import { datetime } from '#lib/format.js';
	import { priorities, ticketMeta } from '#lib/servicedesk/tickets.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { AssignmentPool, Client, Ticket, TicketMeta, TicketSchedule } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Modal from '#lib/ui/Modal.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	/**
	 * Adds or edits a recurring ticket. `from` prefills it from an existing ticket ("Make
	 * recurring" on the ticket page).
	 */
	let { schedule, from, onclose, onsaved }: { schedule?: TicketSchedule; from?: Ticket; onclose: () => void; onsaved?: (s: TicketSchedule) => void } = $props();

	const presets = [
		{ value: '0 9 * * 1-5', label: 'Every weekday at 09:00' },
		{ value: '0 9 * * 1', label: 'Every Monday at 09:00' },
		{ value: '0 9 1 * *', label: 'The 1st of every month at 09:00' },
		{ value: '0 9 1 1,4,7,10 *', label: 'Every quarter, on the 1st at 09:00' },
		{ value: '0 9 1 1 *', label: 'Every year, 1 January at 09:00' },
		{ value: 'custom', label: 'Custom (cron)' }
	];
	const zone = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
	// The modal is mounted for one edit: the props' first values are what it edits.
	const init = untrack(() => schedule ?? null);
	const src = untrack(() => from);
	let d = $state({
		name: init?.name ?? src?.subject ?? '',
		enabled: init?.enabled ?? true,
		client_id: init?.client_id ?? src?.client_id ?? '',
		contact_id: init?.contact_id ?? src?.contact_id ?? '',
		site_id: init?.site_id ?? src?.site_id ?? null,
		template_id: init?.template_id ?? '',
		subject: init?.subject ?? src?.subject ?? '',
		body: init?.body ?? '',
		board_id: init?.board_id ?? src?.board_id ?? '',
		type_id: init?.type_id ?? src?.type_id ?? '',
		category_id: init?.category_id ?? src?.category_id ?? null,
		priority: String(init?.priority ?? src?.priority ?? ''),
		owner: init?.pool_id ? `pool:${init.pool_id}` : (init?.assignee_id ?? src?.assignee_id ?? ''),
		team_id: init?.team_id ?? src?.team_id ?? null,
		cron: init?.cron ?? '0 9 1 * *',
		timezone: init?.timezone ?? zone,
		lead_days: String(Math.floor((init?.lead_minutes ?? 0) / 1440)),
		from_ticket_id: init?.from_ticket_id ?? src?.id ?? null
	});
	let preset = $state(presets.some((p) => p.value === d.cron) ? d.cron : 'custom');

	let meta = $state<TicketMeta | null>(null);
	let clients = $state<Client[]>([]);
	let clientsLoaded = $state(false);
	let contacts = $state<{ id: string; name: string }[]>([]);
	let templates = $state<{ id: string; name: string }[]>([]);
	let pools = $state<AssignmentPool[]>([]);
	$effect(() => {
		ticketMeta().then((m) => (meta = m));
		api.get<Client[]>('/clients').then((c) => (clients = c)).catch(() => {}).finally(() => (clientsLoaded = true));
		api.get<{ id: string; name: string }[]>('/ticket-templates').then((t) => (templates = t)).catch(() => {});
		api.get<AssignmentPool[]>('/assignment-pools').then((p) => (pools = p)).catch(() => {});
	});
	$effect(() => {
		const c = d.client_id;
		if (!c) return void (contacts = []);
		api.get<{ id: string; name: string }[]>(`/contacts?client_id=${c}`).then((list) => (contacts = list)).catch(() => (contacts = []));
	});

	let runs = $state<string[]>([]);
	let cronError = $state('');
	$effect(() => {
		const q = `/schedules/preview?cron=${encodeURIComponent(d.cron)}&timezone=${encodeURIComponent(d.timezone)}`;
		const t = setTimeout(() => {
			api.get<{ runs: string[]; error?: string }>(q).then((r) => {
				runs = r.runs;
				cronError = r.error ?? '';
			}).catch(() => {});
		}, 250);
		return () => clearTimeout(t);
	});

	let saving = $state(false);
	async function save(e: SubmitEvent) {
		e.preventDefault();
		const pool = d.owner.startsWith('pool:') ? d.owner.slice(5) : null;
		const body = {
			name: d.name, enabled: d.enabled, client_id: d.client_id, contact_id: d.contact_id || null, site_id: d.site_id, template_id: d.template_id || null,
			subject: d.subject, body: d.body, board_id: d.board_id || null, type_id: d.type_id || null, category_id: d.category_id,
			priority: d.priority ? Number(d.priority) : null, assignee_id: pool ? null : d.owner || null, pool_id: pool, team_id: d.team_id,
			cron: d.cron, timezone: d.timezone, lead_minutes: Number(d.lead_days || 0) * 1440, from_ticket_id: d.from_ticket_id
		};
		saving = true;
		let saved: TicketSchedule | undefined;
		await attempt(async () => void (saved = await (init ? api.put<TicketSchedule>(`/ticket-schedules/${init.id}`, body) : api.post<TicketSchedule>('/ticket-schedules', body))), `${d.name} saved.`);
		saving = false;
		if (saved) {
			onsaved?.(saved);
			onclose();
		}
	}
</script>

<Modal size="lg" title={init ? `Edit ${init.name}` : from ? 'Make recurring' : 'Add recurring ticket'} description="A ticket opened on a schedule, for maintenance and checks." {onclose}>
	<form id="recurring-form" class="space-y-4" onsubmit={save}>
		<div class="grid gap-4 sm:grid-cols-[1fr_auto] sm:items-end">
			<Field label="Name" id="rec-name" required><Input id="rec-name" bind:value={d.name} required maxlength={120} placeholder="Monthly server patch review" /></Field>
			<Switch checked={d.enabled} onchange={(on) => (d.enabled = on)}>On</Switch>
		</div>
		<div class="grid gap-4 sm:grid-cols-2">
			<Field label="Client" id="rec-client" required>
				{#if clientsLoaded}
					<Select id="rec-client" required bind:value={d.client_id} options={[{ value: '', label: 'Choose a client…', disabled: true }, ...clients.map((c) => ({ value: c.id, label: c.name }))]} />
				{:else}
					<Skeleton class="h-8 w-full" />
				{/if}
			</Field>
			<Field label="Contact" id="rec-contact">
				<Select id="rec-contact" bind:value={d.contact_id} options={[{ value: '', label: 'Nobody' }, ...contacts.map((c) => ({ value: c.id, label: c.name }))]} />
			</Field>
		</div>
		<Field label="Template" id="rec-template" hint="Its subject, description, board, type, priority and checklist; the fields below override them.">
			<Select id="rec-template" bind:value={d.template_id} options={[{ value: '', label: 'None' }, ...templates.map((t) => ({ value: t.id, label: t.name }))]} />
		</Field>
		<Field label="Subject" id="rec-subject" hint={'{{date}} is the date it is due.'}>
			<Input id="rec-subject" bind:value={d.subject} maxlength={300} placeholder={'Patch review {{date}}'} />
		</Field>
		<Field label="Description" id="rec-body"><Textarea id="rec-body" rows={3} bind:value={d.body} /></Field>
		<div class="grid gap-4 sm:grid-cols-3">
			<Field label="Board" id="rec-board">
				<Select id="rec-board" bind:value={d.board_id} options={[{ value: '', label: "The template's, else the first" }, ...(meta?.boards ?? []).map((b) => ({ value: b.id, label: b.name }))]} />
			</Field>
			<Field label="Type" id="rec-type">
				<Select id="rec-type" bind:value={d.type_id} options={[{ value: '', label: 'None' }, ...(meta?.types ?? []).map((t) => ({ value: t.id, label: t.name }))]} />
			</Field>
			<Field label="Priority" id="rec-priority">
				<Select id="rec-priority" bind:value={d.priority} options={[{ value: '', label: "The template's, else P3" }, ...priorities.map((p) => ({ value: String(p.value), label: p.label }))]} />
			</Field>
		</div>
		<Field label="Owner" id="rec-owner">
			<Select
				id="rec-owner"
				bind:value={d.owner}
				options={[{ value: '', label: 'Nobody' }, ...pools.map((p) => ({ value: `pool:${p.id}`, label: `From the ${p.name} pool` })), ...(meta?.technicians ?? []).map((t) => ({ value: t.id, label: t.name }))]}
			/>
		</Field>
		<fieldset class="space-y-3">
			<legend class="label">Repeats</legend>
			<div class="grid gap-4 sm:grid-cols-2">
				<Select aria-label="How often" bind:value={() => preset, (v) => { preset = v; if (v !== 'custom') d.cron = v; }} options={presets} />
				{#if preset === 'custom'}
					<Input aria-label="Cron expression" class="font-mono" bind:value={d.cron} placeholder="minute hour day month weekday" />
				{/if}
			</div>
			<div class="grid gap-4 sm:grid-cols-2">
				<Field label="Time zone" id="rec-tz"><Input id="rec-tz" bind:value={d.timezone} /></Field>
				<Field label="Open it early" id="rec-lead" hint="Days before it's due; the due date is the scheduled time.">
					<Input id="rec-lead" type="number" min={0} max={30} class="w-24" bind:value={d.lead_days} />
				</Field>
			</div>
			{#if cronError}
				<p class="text-danger text-xs" role="alert">{cronError}</p>
			{:else if runs.length}
				<p class="text-muted text-xs">Next: {runs.slice(0, 3).map((r) => datetime(r)).join(', ')}</p>
			{/if}
		</fieldset>
	</form>
	{#snippet footer()}
		<Button onclick={onclose}>Cancel</Button>
		<Button variant="primary" type="submit" form="recurring-form" loading={saving} disabled={!d.client_id}>Save</Button>
	{/snippet}
</Modal>
