<script lang="ts">
	import { goto } from '$app/navigation';
	import { Monitor, Paperclip, Plus, TriangleAlert, X } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { ago, oversized, plural } from '#lib/format.js';
	import type { TicketTemplate } from '#lib/identity.js';
	import { clients, loadClients } from '#lib/scope.svelte.js';
	import { categoriesFor, categoryPath, fromLocalInput } from '#lib/servicedesk/core.svelte.js';
	import { levels, matrixPriority, priorities, ticketMeta, ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { fieldsFor } from '#lib/servicedesk/workspace.svelte.js';
	import { company, session } from '#lib/session.svelte.js';
	import { toast } from '#lib/toast.svelte.js';
	import type { AgentSummary, Contact, DeviceSuggestion, DuplicateTicket, Page, Priority, Ticket, TicketMeta } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import Drawer from '#lib/ui/Drawer.svelte';
	import Field from '#lib/ui/Field.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Segmented from '#lib/ui/Segmented.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import ContactEditor from './ContactEditor.svelte';
	import CustomFieldInput from './CustomFieldInput.svelte';
	import TicketStatus from './TicketStatus.svelte';

	type Agent = Pick<AgentSummary, 'id' | 'hostname'>;
	/**
	 * Opens a ticket in a drawer: client and contact first, then type and category (which bring
	 * their defaults, template and required fields), a warning about likely duplicates, the
	 * description and attachments, the contact's devices, and the rest. "Log a call" is the same
	 * form cut down to the call: who, what, how long, and whether it was solved on the phone.
	 */
	let {
		onclose,
		initial = {}
	}: {
		onclose: () => void;
		initial?: { clientId?: string; contactId?: string; agents?: Agent[]; subject?: string; mode?: 'ticket' | 'call' };
	} = $props();

	// svelte-ignore state_referenced_locally
	const init = initial;
	let mode = $state<'ticket' | 'call'>(init.mode ?? 'ticket');
	let clientId = $state(init.clientId ?? '');
	let contactId = $state(init.contactId ?? '');
	let subject = $state(init.subject ?? '');
	let description = $state('');
	let boardId = $state('');
	let typeId = $state('');
	let categoryId = $state<string | null>(null);
	let impact = $state<'' | 1 | 2 | 3>('');
	let urgency = $state<'' | 1 | 2 | 3>('');
	let priority = $state<Priority>(3);
	let priorityTouched = $state(false);
	let assigneeId = $state('');
	let teamId = $state('');
	let due = $state('');
	let estimate = $state('');
	let agents = $state<Agent[]>(init.agents ?? []);
	let fields = $state<Record<string, string | number | boolean | null>>({});
	let files = $state<File[]>([]);
	let template = $state<TicketTemplate | null>(null);
	// A call.
	let minutes = $state('');
	let solved = $state(false);
	let outcome = $state('');
	let busy = $state(false);
	let addingContact = $state(false);

	let meta = $state<TicketMeta | null>(null);
	let contacts = $state<Contact[]>([]);
	let clientAgents = $state<AgentSummary[]>([]);
	let devices = $state<DeviceSuggestion[]>([]);
	let templates = $state<TicketTemplate[]>([]);
	$effect(() => {
		loadClients();
		ticketMeta().then((m) => {
			meta = m;
			boardId ||= m.boards.find((b) => !b.archived)?.id ?? m.boards[0]?.id ?? '';
		});
	});
	// The client's contacts, agents and templates, for the pickers.
	$effect(() => {
		const c = clientId;
		contacts = [];
		clientAgents = [];
		if (!c) return;
		api.get<Contact[]>(`/contacts?client_id=${c}`).then((l) => {
			if (clientId !== c) return;
			contacts = l;
			if (!contactId && !init.contactId) contactId = l.find((x) => x.is_primary)?.id ?? '';
		});
		api.get<Page<AgentSummary>>(`/agents?client_id=${c}&limit=500&sort=hostname`).then((p) => clientId === c && (clientAgents = p.items));
		api.get<TicketTemplate[]>(`/ticket-templates?client_id=${c}`).then((l) => clientId === c && (templates = l)).catch(() => {});
	});
	// The contact's devices, as suggestions.
	$effect(() => {
		const p = contactId;
		devices = [];
		if (!p) return;
		api.get<DeviceSuggestion[]>(`/tickets/devices?contact_id=${p}`).then((l) => contactId === p && (devices = l)).catch(() => {});
	});
	// Likely duplicates: the contact's open tickets, or the client's with a similar subject (last 7 days).
	let dupes = $state<DuplicateTicket[]>([]);
	$effect(() => {
		const q = { client_id: clientId, contact_id: contactId, subject: subject.trim() };
		if (!q.contact_id && q.subject.length < 4) {
			dupes = [];
			return;
		}
		const timer = setTimeout(() => {
			const p = new URLSearchParams(Object.entries(q).filter(([, v]) => v));
			api.get<DuplicateTicket[]>(`/tickets/duplicates?${p}`).then((l) => (dupes = l)).catch(() => {});
		}, 350);
		return () => clearTimeout(timer);
	});
	$effect(() => {
		if (impact && urgency && !priorityTouched) priority = matrixPriority(impact, urgency);
	});

	const techs = $derived((meta?.technicians ?? []).filter((t) => !t.client_ids || (clientId && t.client_ids.includes(clientId))));
	const canTriage = $derived(session.user?.client_ids === null);
	const types = $derived((meta?.types ?? []).filter((t) => !t.archived));
	const boards = $derived((meta?.boards ?? []).filter((b) => !b.archived));
	const usable = $derived(categoriesFor(meta?.categories ?? [], boardId));
	const path = $derived(categoryPath(meta?.categories ?? [], categoryId));
	const levelsOf = $derived(
		[null, ...path].slice(0, 3).map((parent, i) => ({ parent, value: path[i] ?? '', options: usable.filter((c) => c.parent_id === parent) })).filter((l) => l.options.length)
	);
	// Left unassigned, a board with a default pool gives the ticket an owner from it.
	const poolName = $derived(mode === 'call' ? null : (meta?.boards.find((b) => b.id === boardId)?.default_pool_name ?? null));
	const defs = $derived(fieldsFor(meta?.custom_fields ?? [], boardId, typeId || null));
	const shownDefs = $derived(mode === 'call' ? defs.filter((f) => f.required_on === 'create') : defs);
	const missing = $derived(defs.filter((f) => f.required_on === 'create' && (fields[f.name] === null || fields[f.name] === undefined || fields[f.name] === '')));
	const suggested = $derived(devices.filter((d) => !agents.some((a) => a.id === d.id)));

	function changeClient(v: string) {
		clientId = v;
		contactId = '';
		agents = [];
		template = null;
		if (assigneeId && !techs.some((t) => t.id === assigneeId)) assigneeId = '';
	}
	/** A type brings its board, priority and template (to what's still untouched). */
	function changeType(v: string) {
		typeId = v;
		const t = meta?.types.find((x) => x.id === v);
		if (!t) return;
		if (t.default_board_id && boards.some((b) => b.id === t.default_board_id)) boardId = t.default_board_id;
		if (t.default_priority && !priorityTouched && !(impact && urgency)) priority = t.default_priority;
		const tpl = t.template_id ? templates.find((x) => x.id === t.template_id) : undefined;
		template = tpl ?? null;
		if (tpl && !description.trim()) description = tpl.body;
		if (categoryId && !usable.some((c) => c.id === categoryId)) categoryId = null;
	}
	function pickCategory(level: number, id: string) {
		categoryId = id || (level ? path[level - 1] : null);
		const c = meta?.categories?.find((x) => x.id === categoryId);
		if (c?.default_priority && !priorityTouched && !(impact && urgency)) priority = c.default_priority;
		if (c?.default_team_id && !teamId) teamId = c.default_team_id;
	}
	function changeBoard(v: string) {
		boardId = v;
		if (categoryId && !categoriesFor(meta?.categories ?? [], v).some((c) => c.id === categoryId)) categoryId = null;
	}

	function pickFiles(list: FileList | null) {
		if (!list?.length) return;
		const tooBig = oversized(list, company.attachmentMaxMb);
		if (tooBig) return toast.error(tooBig);
		files = [...files, ...list];
	}

	async function upload(ticketId: string) {
		if (!files.length) return;
		const form = new FormData();
		for (const f of files) form.append('file', f);
		const r = await fetch(`/api/tickets/${ticketId}/attachments`, { method: 'POST', body: form, credentials: 'same-origin' });
		if (!r.ok) toast.error('The ticket was opened, but its attachments could not be uploaded.');
	}

	async function submit(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			const call = mode === 'call';
			const values = Object.fromEntries(Object.entries(fields).filter(([k, v]) => v !== null && v !== '' && defs.some((f) => f.name === k)));
			const t = await api.post<Ticket>('/tickets', {
				subject,
				description,
				client_id: clientId || null,
				contact_id: contactId || null,
				board_id: boardId || null,
				type_id: typeId || null,
				category_id: categoryId,
				priority,
				impact: impact || null,
				urgency: urgency || null,
				assignee_id: assigneeId || (call ? session.user?.id : null) || null,
				team_id: teamId || null,
				agent_ids: agents.map((a) => a.id),
				due_at: call ? null : fromLocalInput(due),
				estimated_minutes: !call && estimate.trim() ? Math.round(Number(estimate) * 60) : null,
				custom_fields: values,
				template_id: !call && template ? template.id : null,
				source: call ? 'phone' : 'dashboard'
			});
			await upload(t.id);
			const mins = Math.round(Number(minutes));
			if (call && mins > 0) {
				await api.post('/time', { ticket_id: t.id, minutes: mins, note: 'Phone call' }).catch((err) => toast.error(err));
			}
			if (call && solved && outcome.trim()) {
				const board = meta?.boards.find((b) => b.id === t.board_id);
				const resolved = board?.statuses.find((s) => s.category === 'resolved');
				await api.post(`/tickets/${t.id}/events`, { kind: 'resolution', body: outcome, public: true, status_id: resolved?.id ?? null }).catch((err) => toast.error(err));
			}
			toast.success(call ? `Call logged as ${ticketNumber(t.number)}.` : `${ticketNumber(t.number)} opened.`);
			onclose();
			await goto(`/tickets/${t.id}`);
		} catch (err) {
			toast.error(err);
		} finally {
			busy = false;
		}
	}
	const ready = $derived(!!subject.trim() && (!!clientId || canTriage) && !missing.length && (mode !== 'call' || !solved || !!outcome.trim()));
</script>

<Drawer open title={mode === 'call' ? 'Log a call' : 'New ticket'} side="right" width="w-[40rem]" {onclose}>
	<form id="new-ticket" class="space-y-5 px-5 pb-24" onsubmit={submit} aria-label={mode === 'call' ? 'Log a call' : 'New ticket'}>
		<Segmented label="What" value={mode} onchange={(v) => (mode = v)} options={[{ value: 'ticket', label: 'New ticket' }, { value: 'call', label: 'Log a call' }]} />

		<fieldset class="grid gap-3 sm:grid-cols-2">
			<legend class="sr-only">Who</legend>
			<Field label="Client" id="nt-client" required={!canTriage} hint={canTriage && !clientId ? 'Leave empty to file it in triage.' : undefined}>
				<Combobox id="nt-client" value={clientId} clearable onchange={changeClient} placeholder="Choose a client…" items={clients.list.map((c) => ({ value: c.id, label: c.name }))} />
			</Field>
			<Field label="Contact" id="nt-contact">
				<div class="flex gap-2">
					<Select
						id="nt-contact"
						class="min-w-0 flex-1"
						bind:value={contactId}
						disabled={!clientId}
						options={[{ value: '', label: clientId && !contacts.length ? 'No contacts yet' : 'No contact' }, ...contacts.map((c) => ({ value: c.id, label: c.email ? `${c.name} <${c.email}>` : c.name }))]}
					/>
					<IconButton icon={Plus} label="New contact" disabled={!clientId} onclick={() => (addingContact = true)} />
				</div>
			</Field>
		</fieldset>

		{#if mode === 'ticket'}
			<fieldset class="grid gap-3 sm:grid-cols-2">
				<legend class="sr-only">Kind</legend>
				<Field label="Type" id="nt-type" hint={template ? `Starts with the ${template.name} checklist (${plural(template.checklist.length, 'item')}).` : undefined}>
					<Select id="nt-type" class="w-full" value={typeId} onchange={(e) => changeType(e.currentTarget.value)} options={[{ value: '', label: 'None' }, ...types.map((t) => ({ value: t.id, label: t.name }))]} />
				</Field>
				{#if levelsOf.length}
					<div class="space-y-2">
						<span class="label" id="nt-cat-l">Category</span>
						{#each levelsOf as l, i (`${i}:${l.parent}`)}
							<Select
								aria-label={['Category', 'Subcategory', 'Item'][i]}
								class="w-full"
								value={l.value}
								onchange={(e) => pickCategory(i, e.currentTarget.value)}
								options={[{ value: '', label: i ? 'Any' : 'None' }, ...l.options.map((c) => ({ value: c.id, label: c.name }))]}
							/>
						{/each}
					</div>
				{/if}
			</fieldset>
		{/if}

		<Field label={mode === 'call' ? 'What the call was about' : 'Subject'} id="nt-subject" required>
			<!-- svelte-ignore a11y_autofocus -->
			<Input id="nt-subject" bind:value={subject} required maxlength={300} autofocus autocomplete="off" />
		</Field>

		{#if dupes.length}
			<section class="border-warning/40 bg-warning-soft/40 rounded-md border px-3 py-2.5 text-sm" aria-labelledby="nt-dupes-h" role="status">
				<h3 id="nt-dupes-h" class="text-warning mb-1.5 flex items-center gap-1.5 text-xs font-semibold"><TriangleAlert class="size-3.5" aria-hidden="true" />Might already be open</h3>
				<ul class="space-y-1.5">
					{#each dupes as d (d.id)}
						<li class="flex items-center gap-2">
							<span class="text-muted font-mono text-xs">{ticketNumber(d.number)}</span>
							<span class="min-w-0 flex-1 truncate" title={d.subject}>{d.subject}</span>
							<span class="text-muted hidden text-xs sm:inline">{d.same_contact ? 'same contact' : (d.contact_name ?? '')} · {ago(d.created_at)}</span>
							<TicketStatus name={d.status_name} category={d.status_category} />
							<Button size="xs" href="/tickets/{d.id}" onclick={() => onclose()}>Add to it instead</Button>
						</li>
					{/each}
				</ul>
			</section>
		{/if}

		<Field label={mode === 'call' ? 'Notes' : 'Description'} id="nt-desc" hint={mode === 'call' ? 'What they said. The client sees it in the portal.' : 'Markdown. What the client asked for, or what\'s wrong. Visible to the client in the portal.'}>
			<Textarea id="nt-desc" rows={mode === 'call' ? 4 : 6} bind:value={description} />
		</Field>

		{#if mode === 'ticket'}
			<div>
				{#if files.length}
					<ul class="mb-2 flex flex-wrap gap-1.5">
						{#each files as f, i (`${i}:${f.name}`)}
							<li class="bg-sunken border-border inline-flex h-7 items-center gap-1 rounded-md border pr-1 pl-2 text-xs">
								<Paperclip class="size-3.5" aria-hidden="true" />{f.name}
								<button type="button" class="text-muted hover:text-fg rounded p-0.5" aria-label="Don't attach {f.name}" onclick={() => (files = files.filter((_, j) => j !== i))}><X class="size-3.5" /></button>
							</li>
						{/each}
					</ul>
				{/if}
				<label class="text-muted hover:text-fg inline-flex cursor-pointer items-center gap-1.5 text-xs font-semibold">
					<Paperclip class="size-3.5" aria-hidden="true" />Attach files
					<input type="file" multiple class="sr-only" onchange={(e) => pickFiles(e.currentTarget.files)} />
				</label>
			</div>
		{/if}

		{#if mode === 'call'}
			<fieldset class="grid gap-3 sm:grid-cols-2">
				<legend class="sr-only">The call</legend>
				<Field label="Minutes on the call" id="nt-minutes" hint="Logged as your time.">
					<Input id="nt-minutes" type="number" min="1" max="1440" step="1" bind:value={minutes} />
				</Field>
				<div class="sm:pt-7"><Checkbox bind:checked={solved}>Solved on the call</Checkbox></div>
			</fieldset>
			{#if solved}
				<Field label="What fixed it" id="nt-outcome" required hint="Saved as the resolution, which the client sees.">
					<Textarea id="nt-outcome" rows={3} bind:value={outcome} />
				</Field>
			{/if}
		{/if}

		<Field label="Devices" id="nt-agent" hint={mode === 'call' ? undefined : 'Their live state shows on the ticket, with remote tools one click away.'}>
			{#if agents.length}
				<ul class="mb-2 flex flex-wrap gap-1.5">
					{#each agents as a (a.id)}
						<li class="bg-sunken border-border inline-flex h-7 items-center gap-1 rounded-md border pr-1 pl-2 text-sm">
							{a.hostname}
							<button type="button" class="text-muted hover:text-fg rounded p-0.5" aria-label="Remove {a.hostname}" onclick={() => (agents = agents.filter((x) => x.id !== a.id))}><X class="size-3.5" /></button>
						</li>
					{/each}
				</ul>
			{/if}
			{#if suggested.length}
				<div class="mb-2 flex flex-wrap items-center gap-1.5 text-xs">
					<span class="text-muted">Probably theirs:</span>
					{#each suggested as d (d.id)}
						<button
							type="button"
							class="border-border hover:bg-hover inline-flex h-7 cursor-pointer items-center gap-1 rounded-md border border-dashed px-2"
							title={d.by_mdm ? 'Their device in Intune' : d.by_login ? `Signed in as ${d.by_login}` : `On ${plural(d.on_tickets, 'earlier ticket')}`}
							onclick={() => (agents = [...agents, { id: d.id, hostname: d.hostname }])}
						>
							<Monitor class="size-3.5" aria-hidden="true" />{d.hostname}<Plus class="text-muted size-3" aria-hidden="true" />
						</button>
					{/each}
				</div>
			{/if}
			{#key agents.length}
				<Combobox
					id="nt-agent"
					value=""
					disabled={!clientId}
					placeholder={clientId ? 'Link a device…' : 'Choose a client first'}
					items={clientAgents.filter((a) => !agents.some((x) => x.id === a.id)).map((a) => ({ value: a.id, label: a.hostname, hint: a.site_name }))}
					onchange={(v) => {
						const a = clientAgents.find((x) => x.id === v);
						if (a) agents = [...agents, a];
					}}
				/>
			{/key}
		</Field>

		{#if shownDefs.length}
			<fieldset class="border-border grid gap-3 border-t pt-4 sm:grid-cols-2">
				<legend class="sr-only">Custom fields</legend>
				{#each shownDefs as f (f.id)}
					<Field label={f.label} id="nt-cf-{f.name}" required={f.required_on === 'create'} hint={f.description || (f.required_on === 'resolve' ? 'Needed before it can be resolved.' : undefined)}>
						<CustomFieldInput id="nt-cf-{f.name}" kind={f.kind} options={f.options} value={fields[f.name] ?? null} required={f.required_on === 'create'} onchange={(v) => (fields = { ...fields, [f.name]: v })} />
					</Field>
				{/each}
			</fieldset>
		{/if}

		{#if mode === 'ticket'}
			<fieldset class="border-border grid gap-3 border-t pt-4 sm:grid-cols-2">
				<legend class="sr-only">Routing</legend>
				<Field label="Board" id="nt-board">
					<Select id="nt-board" class="w-full" value={boardId} onchange={(e) => changeBoard(e.currentTarget.value)} options={boards.map((b) => ({ value: b.id, label: b.name }))} />
				</Field>
				<Field label="Owner" id="nt-assignee">
					<Select id="nt-assignee" class="w-full" bind:value={assigneeId} options={[{ value: '', label: poolName ? `The board's pool (${poolName})` : 'Unassigned' }, ...techs.map((t) => ({ value: t.id, label: t.name }))]} />
				</Field>
				<Field label="Impact" id="nt-impact">
					<Select id="nt-impact" class="w-full" bind:value={impact} options={[{ value: '', label: '–' }, ...levels.map((l) => ({ value: l.value, label: l.label }))]} />
				</Field>
				<Field label="Urgency" id="nt-urgency">
					<Select id="nt-urgency" class="w-full" bind:value={urgency} options={[{ value: '', label: '–' }, ...levels.map((l) => ({ value: l.value, label: l.label }))]} />
				</Field>
				<Field label="Priority" id="nt-priority" hint={impact && urgency && !priorityTouched ? 'From impact and urgency.' : undefined}>
					<Select id="nt-priority" class="w-full" bind:value={priority} onchange={() => (priorityTouched = true)} options={priorities.map((p) => ({ value: p.value, label: p.label }))} />
				</Field>
				{#if meta?.teams?.length}
					<Field label="Team" id="nt-team">
						<Select id="nt-team" class="w-full" bind:value={teamId} options={[{ value: '', label: "The board's" }, ...meta.teams.map((x) => ({ value: x.id, label: x.name }))]} />
					</Field>
				{/if}
				<Field label="Due" id="nt-due"><Input id="nt-due" type="datetime-local" bind:value={due} /></Field>
				<Field label="Estimate (hours)" id="nt-estimate"><Input id="nt-estimate" type="number" min="0" step="0.25" bind:value={estimate} /></Field>
			</fieldset>
		{/if}
	</form>
	<div class="border-border bg-raised sticky bottom-0 flex items-center justify-end gap-2 border-t px-5 py-3">
		{#if missing.length}<span class="text-muted mr-auto text-xs">Fill in {missing.map((f) => f.label).join(', ')}</span>{/if}
		<Button variant="ghost" onclick={onclose}>Cancel</Button>
		<Button variant="primary" type="submit" form="new-ticket" loading={busy} disabled={!ready}>{mode === 'call' ? 'Log call' : 'Open ticket'}</Button>
	</div>
</Drawer>

{#if addingContact && clientId}
	<ContactEditor
		contact={null}
		{clientId}
		onclose={() => (addingContact = false)}
		onsaved={(c) => {
			contacts = [...contacts, c].sort((a, b) => a.name.localeCompare(b.name));
			contactId = c.id;
			addingContact = false;
		}}
	/>
{/if}
