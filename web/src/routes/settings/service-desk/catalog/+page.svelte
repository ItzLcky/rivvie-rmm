<script lang="ts">
	import { ArrowDown, ArrowUp, LayoutGrid, Pencil, Plus, Trash2 } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { cx, plural } from '#lib/format.js';
	import type { TicketTemplate } from '#lib/identity.js';
	import { requestIcon, requestIcons } from '#lib/portal/icons.js';
	import { resource } from '#lib/resource.svelte.js';
	import { clients, loadClients } from '#lib/scope.svelte.js';
	import { ticketMeta } from '#lib/servicedesk/tickets.svelte.js';
	import type { RequestForm, RequestQuestionKind } from '#lib/servicedesk/types.js';
	import { attempt } from '#lib/toast.svelte.js';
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
	import PickMany from '../rules/PickMany.svelte';

	/** The portal's request catalog: the cards a client picks from, each with its own questions. */
	const forms = resource(() => api.get<RequestForm[]>('/request-forms'));
	const meta = resource(() => ticketMeta(true));
	const templates = resource(() => api.get<TicketTemplate[]>('/ticket-templates').catch(() => [] as TicketTemplate[]));
	$effect(() => {
		loadClients();
	});

	const kinds: { value: RequestQuestionKind; label: string }[] = [
		{ value: 'text', label: 'Short text' },
		{ value: 'long', label: 'Long text' },
		{ value: 'number', label: 'Number' },
		{ value: 'date', label: 'Date' },
		{ value: 'select', label: 'Choice' },
		{ value: 'checkbox', label: 'Tick box' },
		{ value: 'file', label: 'File' }
	];
	const kindOfField: Record<string, RequestQuestionKind> = { text: 'text', number: 'number', date: 'date', select: 'select', bool: 'checkbox' };

	type QDraft = { key: number; label: string; help: string; kind: RequestQuestionKind; options: string; required: boolean; field_id: string };
	type Draft = {
		id: string | null; name: string; description: string; icon: string; type_id: string; category_id: string; board_id: string; template_id: string;
		client_ids: string[]; enabled: boolean; questions: QDraft[];
	};
	let draft = $state<Draft | null>(null);
	let saving = $state(false);
	let qkey = 0;

	function edit(f?: RequestForm) {
		draft = {
			id: f?.id ?? null, name: f?.name ?? '', description: f?.description ?? '', icon: f?.icon ?? 'life-buoy', type_id: f?.type_id ?? '',
			category_id: f?.category_id ?? '', board_id: f?.board_id ?? '', template_id: f?.template_id ?? '', client_ids: [...(f?.client_ids ?? [])],
			enabled: f?.enabled ?? true,
			questions: (f?.questions ?? []).map((q) => ({
				key: ++qkey, label: q.label, help: q.help, kind: q.kind, options: q.field_id ? '' : q.options.join('\n'), required: q.required, field_id: q.field_id ?? ''
			}))
		};
	}
	function addQuestion() {
		draft!.questions = [...draft!.questions, { key: ++qkey, label: '', help: '', kind: 'text', options: '', required: false, field_id: '' }];
	}
	function moveQuestion(i: number, by: -1 | 1) {
		const q = [...draft!.questions];
		[q[i], q[i + by]] = [q[i + by], q[i]];
		draft!.questions = q;
	}
	function mapField(q: QDraft, id: string) {
		q.field_id = id;
		const f = meta.data?.custom_fields?.find((x) => x.id === id);
		if (f && !(f.kind === 'text' && (q.kind === 'text' || q.kind === 'long'))) q.kind = kindOfField[f.kind] ?? 'text';
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		const d = draft!;
		const body = {
			name: d.name, description: d.description, icon: d.icon, type_id: d.type_id || null, category_id: d.category_id || null, board_id: d.board_id || null,
			template_id: d.template_id || null, client_ids: d.client_ids, enabled: d.enabled,
			questions: d.questions.map((q) => ({
				label: q.label, help: q.help, kind: q.kind, required: q.required, field_id: q.field_id || null,
				options: q.kind === 'select' && !q.field_id ? q.options.split('\n').map((o) => o.trim()).filter(Boolean) : []
			}))
		};
		saving = true;
		const ok = await attempt(() => (d.id ? api.put(`/request-forms/${d.id}`, body) : api.post('/request-forms', body)), `${d.name} saved.`);
		saving = false;
		if (ok) {
			draft = null;
			forms.reload();
		}
	}
	async function remove(f: RequestForm) {
		const ok = await confirmAction({
			title: `Delete ${f.name}?`,
			message: f.used ? `Clients can't pick it any more. The ${plural(f.used, 'request')} made with it stay as they are.` : "Clients can't pick it any more.",
			confirmLabel: 'Delete form',
			danger: true
		});
		if (ok && (await attempt(() => api.del(`/request-forms/${f.id}`), `${f.name} deleted.`))) forms.reload();
	}
	async function move(list: RequestForm[], i: number, by: -1 | 1) {
		const ids = list.map((f) => f.id);
		[ids[i], ids[i + by]] = [ids[i + by], ids[i]];
		if (await attempt(() => api.put('/request-forms/order', { ids }))) forms.reload();
	}
	async function toggle(f: RequestForm, on: boolean) {
		const body = {
			name: f.name, description: f.description, icon: f.icon, type_id: f.type_id, category_id: f.category_id, board_id: f.board_id, template_id: f.template_id,
			client_ids: f.client_ids, enabled: on, questions: f.questions.map((q) => ({ label: q.label, help: q.help, kind: q.kind, required: q.required, field_id: q.field_id, options: q.field_id ? [] : q.options }))
		};
		if (await attempt(() => api.put(`/request-forms/${f.id}`, body), on ? `${f.name} is in the catalog.` : `${f.name} is hidden.`)) forms.reload();
	}

	const typeOptions = $derived([{ value: '', label: 'No type' }, ...(meta.data?.types ?? []).filter((t) => !t.archived || t.id === draft?.type_id).map((t) => ({ value: t.id, label: t.name }))]);
	const boardOptions = $derived([{ value: '', label: "The type's board, else the portal's" }, ...(meta.data?.boards ?? []).filter((b) => !b.archived || b.id === draft?.board_id).map((b) => ({ value: b.id, label: b.name }))]);
	const categoryOptions = $derived([
		{ value: '', label: 'No category' },
		...(meta.data?.categories ?? []).filter((c) => !c.archived || c.id === draft?.category_id).map((c) => ({ value: c.id, label: `${'  '.repeat(c.depth - 1)}${c.depth > 1 ? '› ' : ''}${c.name}` }))
	]);
	const templateOptions = $derived([{ value: '', label: "The type's template, if any" }, ...(templates.data ?? []).map((t) => ({ value: t.id, label: t.client_name ? `${t.name} (${t.client_name})` : t.name }))]);
	const fieldOptions = $derived([{ value: '', label: 'Add to the description' }, ...(meta.data?.custom_fields ?? []).map((f) => ({ value: f.id, label: `Field: ${f.label}` }))]);
	const where = (f: RequestForm) =>
		[f.type_name, f.category_name, f.board_name].filter(Boolean).join(' · ') || 'Portal board';
</script>

<ServiceDeskNav />
<div class="max-w-4xl space-y-5">
	<section class="card" aria-labelledby="catalog-h">
		<header class="border-border flex flex-wrap items-center justify-between gap-3 border-b px-5 py-3">
			<div>
				<h2 id="catalog-h" class="font-semibold">Request catalog</h2>
				<p class="text-muted text-xs">What clients pick from when they open a request in the portal. Each form sets the type, category and board, and asks its own questions. “Something else” is always there too.</p>
			</div>
			<Button variant="primary" icon={Plus} onclick={() => edit()}>Add form</Button>
		</header>
		<Async res={forms} compact>
			{#snippet children(list)}
				{#if list.length}
					<ul class="divide-border divide-y">
						{#each list as f, i (f.id)}
							{@const Icon = requestIcon(f.icon)}
							<li class={cx('flex items-start gap-3 px-5 py-3 text-sm', !f.enabled && 'opacity-70')}>
								<span class="bg-accent-soft text-accent mt-0.5 inline-flex size-8 shrink-0 items-center justify-center rounded-md"><Icon class="size-4" /></span>
								<div class="min-w-0 flex-1 space-y-0.5">
									<div class="flex flex-wrap items-center gap-2 font-medium">
										{f.name}
										{#if !f.enabled}<Badge tone="neutral">Hidden</Badge>{/if}
										{#if f.client_ids.length}<Badge tone="info">{plural(f.client_ids.length, 'client')}</Badge>{/if}
									</div>
									<div class="text-muted text-xs">{where(f)} · {plural(f.questions.length, 'question')}{#if f.used} · {plural(f.used, 'request')}{/if}</div>
									{#if f.description}<div class="text-muted line-clamp-1 text-xs">{f.description}</div>{/if}
								</div>
								<Switch label="Show {f.name} in the catalog" checked={f.enabled} onchange={(on) => toggle(f, on)} />
								<IconButton icon={ArrowUp} size="sm" label="Move {f.name} up" disabled={i === 0} onclick={() => move(list, i, -1)} />
								<IconButton icon={ArrowDown} size="sm" label="Move {f.name} down" disabled={i === list.length - 1} onclick={() => move(list, i, 1)} />
								<IconButton icon={Pencil} size="sm" label="Edit {f.name}" onclick={() => edit(f)} />
								<IconButton icon={Trash2} size="sm" variant="danger-ghost" label="Delete {f.name}" onclick={() => remove(f)} />
							</li>
						{/each}
					</ul>
				{:else}
					<EmptyState compact icon={LayoutGrid} title="No request forms" description="Until you add some, clients describe every request in their own words. For example: New starter, Password reset, Order a laptop." />
				{/if}
			{/snippet}
		</Async>
	</section>
</div>

{#if draft}
	{@const d = draft}
	<Modal title={d.id ? `Edit ${d.name}` : 'Add request form'} size="lg" onclose={() => (draft = null)}>
		<form id="form-form" class="space-y-4" onsubmit={save}>
			<div class="grid gap-4 sm:grid-cols-[minmax(0,1fr)_12rem]">
				<Field label="Name" id="rf-name" required><Input id="rf-name" bind:value={d.name} required maxlength={80} placeholder="New starter" /></Field>
				<Field label="Icon" id="rf-icon">
					<Select id="rf-icon" bind:value={d.icon} options={Object.keys(requestIcons).map((k) => ({ value: k, label: k.replace(/-/g, ' ') }))} />
				</Field>
			</div>
			<Field label="Description" id="rf-desc" hint="Shown on the card. Up to 500 characters.">
				<Textarea id="rf-desc" rows={2} maxlength={500} bind:value={d.description} />
			</Field>
			<div class="grid gap-4 sm:grid-cols-2">
				<Field label="Ticket type" id="rf-type"><Select id="rf-type" bind:value={d.type_id} options={typeOptions} /></Field>
				<Field label="Category" id="rf-cat"><Select id="rf-cat" bind:value={d.category_id} options={categoryOptions} /></Field>
				<Field label="Board" id="rf-board"><Select id="rf-board" bind:value={d.board_id} options={boardOptions} /></Field>
				<Field label="Checklist template" id="rf-tpl"><Select id="rf-tpl" bind:value={d.template_id} options={templateOptions} /></Field>
			</div>
			<Field label="Clients" id="rf-clients" hint="Empty: every client sees it.">
				<PickMany id="rf-clients" label="Clients" placeholder="Limit to a client…" items={clients.list.map((c) => ({ value: c.id, label: c.name }))} bind:value={d.client_ids} />
			</Field>
			<Checkbox checked={d.enabled} onchange={(on: boolean) => (d.enabled = on)}>Show it in the catalog</Checkbox>

			<fieldset class="space-y-3">
				<legend class="label">Questions</legend>
				<p class="hint mt-0">Answers go into a ticket field, or are added to the request's description. The subject, description, urgency and attachments are always asked.</p>
				{#each d.questions as q, i (q.key)}
					<div class="border-border space-y-3 rounded-md border p-3">
						<div class="flex items-start gap-2">
							<div class="grid min-w-0 flex-1 gap-3 sm:grid-cols-[minmax(0,1fr)_9rem]">
								<div>
									<label class="label" for="q-{q.key}-label">Question {i + 1}</label>
									<Input id="q-{q.key}-label" bind:value={q.label} required maxlength={200} placeholder="Start date" />
								</div>
								<div>
									<label class="label" for="q-{q.key}-kind">Answer</label>
									<Select id="q-{q.key}-kind" bind:value={q.kind} options={kinds.filter((k) => !q.field_id || k.value !== 'file')} />
								</div>
							</div>
							<div class="flex shrink-0 gap-0.5 pt-6">
								<IconButton icon={ArrowUp} size="sm" label="Move question {i + 1} up" disabled={i === 0} onclick={() => moveQuestion(i, -1)} />
								<IconButton icon={ArrowDown} size="sm" label="Move question {i + 1} down" disabled={i === d.questions.length - 1} onclick={() => moveQuestion(i, 1)} />
								<IconButton icon={Trash2} size="sm" variant="danger-ghost" label="Remove question {i + 1}" onclick={() => (d.questions = d.questions.filter((x) => x.key !== q.key))} />
							</div>
						</div>
						<div class="grid gap-3 sm:grid-cols-2">
							<div>
								<label class="label" for="q-{q.key}-help">Help text</label>
								<Input id="q-{q.key}-help" bind:value={q.help} maxlength={500} />
							</div>
							{#if q.kind !== 'file'}
								<div>
									<label class="label" for="q-{q.key}-field">Store the answer</label>
									<Select id="q-{q.key}-field" value={q.field_id} onchange={(e) => mapField(q, e.currentTarget.value)} options={fieldOptions} />
								</div>
							{/if}
						</div>
						{#if q.kind === 'select' && !q.field_id}
							<div>
								<label class="label" for="q-{q.key}-opts">Choices</label>
								<Textarea id="q-{q.key}-opts" rows={3} bind:value={q.options} placeholder={'One per line'} />
							</div>
						{/if}
						<Checkbox checked={q.required} onchange={(on: boolean) => (q.required = on)}>Required</Checkbox>
					</div>
				{/each}
				<Button size="sm" icon={Plus} onclick={addQuestion} disabled={d.questions.length >= 40}>Add question</Button>
			</fieldset>
		</form>
		{#snippet footer()}
			<Button onclick={() => (draft = null)}>Cancel</Button>
			<Button variant="primary" type="submit" form="form-form" loading={saving}>Save</Button>
		{/snippet}
	</Modal>
{/if}
