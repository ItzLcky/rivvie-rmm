<script lang="ts">
	import { api } from '#lib/api.js';
	import { resource } from '#lib/resource.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { TicketDetail } from '#lib/types.js';
	import type { Project } from '#lib/work/types.js';
	import Async from '#lib/ui/Async.svelte';
	import Button from '#lib/ui/Button.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Modal from '#lib/ui/Modal.svelte';
	import Select from '#lib/ui/Select.svelte';

	/** Adds the ticket to one of its client's open projects as a task linked to it. */
	let { t, onclose, ondone }: { t: TicketDetail; onclose: () => void; ondone: () => void } = $props();

	const projects = resource(() => api.get<Project[]>(`/projects?client_id=${t.client_id}`));
	let projectId = $state('');
	let phase = $state('');
	let busy = $state(false);
	$effect(() => {
		if (!projectId && projects.data?.length) projectId = projects.data[0].id;
	});
	async function save(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		const name = projects.data?.find((p) => p.id === projectId)?.name ?? 'the project';
		const ok = await attempt(() => api.post(`/tickets/${t.id}/project-task`, { project_id: projectId, phase }), `Added to ${name}.`);
		busy = false;
		if (ok) {
			ondone();
			onclose();
		}
	}
</script>

<Modal title="Add to a project" description="The ticket becomes a task in one of {t.client_name}'s projects, linked both ways." {onclose} size="sm">
	<Async res={projects} compact>
		{#snippet children(list)}
			{#if list.length}
				<form id="pt-form" class="space-y-4" onsubmit={save}>
					<Field label="Project" id="pt-project"><Select id="pt-project" class="w-full" bind:value={projectId} options={list.map((p) => ({ value: p.id, label: p.name }))} /></Field>
					<Field label="Phase" id="pt-phase" hint="Optional."><Input id="pt-phase" bind:value={phase} maxlength={100} /></Field>
				</form>
			{:else}
				<EmptyState compact title="No open projects" description="{t.client_name} has no planned or active projects." />
			{/if}
		{/snippet}
	</Async>
	{#snippet footer()}
		<Button variant="ghost" onclick={onclose}>Cancel</Button>
		<Button variant="primary" type="submit" form="pt-form" loading={busy} disabled={!projectId}>Add task</Button>
	{/snippet}
</Modal>
