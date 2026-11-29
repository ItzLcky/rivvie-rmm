<script lang="ts">
	import { Pencil } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { TicketDetail } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	/**
	 * Above the conversation: the internal summary (the state of play for whoever picks the
	 * ticket up next). Staff only. Pinned entries are listed by the timeline itself.
	 */
	let { t, tech, onchange }: { t: TicketDetail; tech: boolean; onchange: () => unknown } = $props();

	const editable = $derived(tech && !t.merged_into);
	let editing = $state(false);
	let draft = $state('');
	let saving = $state(false);
	async function save(e: SubmitEvent) {
		e.preventDefault();
		saving = true;
		const ok = await attempt(() => api.put(`/tickets/${t.id}/summary`, { summary: draft }), 'Summary saved.');
		saving = false;
		if (ok) {
			editing = false;
			onchange();
		}
	}
</script>

{#if tech && (t.summary || editable)}
	<section class="border-warning/30 bg-warning-soft/25 rounded-panel border" aria-labelledby="summary-h">
		<header class="flex items-center justify-between gap-2 px-4 pt-3">
			<h2 id="summary-h" class="text-sm font-semibold">Internal summary</h2>
			{#if editable && !editing}
				<IconButton size="sm" icon={Pencil} label={t.summary ? 'Edit the summary' : 'Write a summary'} onclick={() => ((draft = t.summary), (editing = true))} />
			{/if}
		</header>
		{#if editing}
			<form class="space-y-2 px-4 pt-2 pb-3" onsubmit={save}>
				<Textarea aria-label="Internal summary" rows={3} bind:value={draft} maxlength={4000} placeholder="Where it stands, what's been tried, what's next…" />
				<div class="flex justify-end gap-2">
					<Button size="sm" variant="ghost" onclick={() => (editing = false)}>Cancel</Button>
					<Button size="sm" variant="primary" type="submit" loading={saving}>Save</Button>
				</div>
			</form>
		{:else if t.summary}
			<p class="px-4 pt-1 pb-3 text-sm break-words whitespace-pre-wrap">{t.summary}</p>
		{:else}
			<p class="text-muted px-4 pt-1 pb-3 text-sm">No summary yet. Only your team sees it.</p>
		{/if}
	</section>
{/if}
