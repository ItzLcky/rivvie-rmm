<script lang="ts">
	import { Pencil, Plus, Trash2, TriangleAlert } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { cx } from '#lib/format.js';
	import { resource } from '#lib/resource.svelte.js';
	import { severityTone } from '#lib/servicedesk/workspace.svelte.js';
	import { can } from '#lib/session.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { AlertSeverity, ClientAlertNote } from '#lib/types.js';
	import Async from '#lib/ui/Async.svelte';
	import Badge, { toneClasses } from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Field from '#lib/ui/Field.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Modal from '#lib/ui/Modal.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	/** A client's alert notes ("No work without a PO"), shown as a banner on its tickets. */
	let { clientId, clientName }: { clientId: string; clientName: string } = $props();

	const notes = resource(() => api.get<ClientAlertNote[]>(`/clients/${clientId}/alert-notes`));
	const severities: { value: AlertSeverity; label: string }[] = [
		{ value: 'info', label: 'Information' },
		{ value: 'warning', label: 'Warning' },
		{ value: 'danger', label: 'Important' }
	];
	let draft = $state<{ id: string | null; body: string; severity: AlertSeverity; show_on_tickets: boolean } | null>(null);
	let busy = $state(false);
	async function save(e: SubmitEvent) {
		e.preventDefault();
		const d = draft!;
		const body = { body: d.body, severity: d.severity, show_on_tickets: d.show_on_tickets };
		busy = true;
		const ok = await attempt(() => (d.id ? api.put(`/clients/${clientId}/alert-notes/${d.id}`, body) : api.post(`/clients/${clientId}/alert-notes`, body)), 'Alert note saved.');
		busy = false;
		if (ok) {
			draft = null;
			notes.reload();
		}
	}
	async function remove(n: ClientAlertNote) {
		const ok = await confirmAction({ title: 'Delete this alert note?', message: n.body, confirmLabel: 'Delete', danger: true });
		if (ok && (await attempt(() => api.del(`/clients/${clientId}/alert-notes/${n.id}`), 'Deleted.'))) notes.reload();
	}
</script>

<section class="card" aria-labelledby="alert-notes-h">
	<header class="panel-head">
		<div class="min-w-0">
			<h2 id="alert-notes-h" class="panel-title">Alert notes</h2>
			<p class="text-muted text-xs">Shown at the top of {clientName}'s tickets, e.g. "No work without a PO".</p>
		</div>
		{#if can('technician')}<Button size="sm" icon={Plus} onclick={() => (draft = { id: null, body: '', severity: 'warning', show_on_tickets: true })}>Add note</Button>{/if}
	</header>
	<Async res={notes} compact>
		{#snippet children(list)}
			{#if list.length}
				<ul class="divide-border divide-y">
					{#each list as n (n.id)}
						<li class="flex items-start gap-3 px-4 py-2.5 text-sm">
							<span class={cx('mt-0.5 inline-flex size-6 shrink-0 items-center justify-center rounded-full', toneClasses[severityTone[n.severity]])}><TriangleAlert class="size-3.5" aria-hidden="true" /></span>
							<div class="min-w-0 flex-1">
								<p class="break-words">{n.body}</p>
								<p class="text-muted text-xs">{severities.find((s) => s.value === n.severity)?.label}{#if n.created_by_name} · {n.created_by_name}{/if}{#if !n.show_on_tickets} · <Badge>Not on tickets</Badge>{/if}</p>
							</div>
							{#if can('technician')}
								<IconButton icon={Pencil} size="sm" label="Edit note" onclick={() => (draft = { id: n.id, body: n.body, severity: n.severity, show_on_tickets: n.show_on_tickets })} />
								<IconButton icon={Trash2} size="sm" variant="danger-ghost" label="Delete note" onclick={() => remove(n)} />
							{/if}
						</li>
					{/each}
				</ul>
			{:else}
				<EmptyState compact title="No alert notes" />
			{/if}
		{/snippet}
	</Async>
</section>

{#if draft}
	<Modal title={draft.id ? 'Edit alert note' : 'New alert note'} onclose={() => (draft = null)} size="sm">
		<form id="alert-note-form" class="space-y-4" onsubmit={save}>
			<Field label="Note" id="an-body" hint="Up to 500 characters."><Textarea id="an-body" rows={3} maxlength={500} bind:value={draft.body} required /></Field>
			<Field label="How important" id="an-severity"><Select id="an-severity" class="w-full" bind:value={draft.severity} options={severities} /></Field>
			<Switch bind:checked={draft.show_on_tickets}>Show on tickets</Switch>
		</form>
		{#snippet footer()}
			<Button variant="ghost" onclick={() => (draft = null)}>Cancel</Button>
			<Button variant="primary" type="submit" form="alert-note-form" loading={busy} disabled={!draft?.body.trim()}>Save</Button>
		{/snippet}
	</Modal>
{/if}
