<script lang="ts">
	import { Pencil, Pin, PinOff } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { ago, datetime } from '#lib/format.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { TicketDetail, TicketEvent } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	/**
	 * Above the conversation: the internal summary (the state of play for whoever picks the
	 * ticket up next) and the entries pinned to the top (`data.pinned`). Staff only.
	 */
	let { t, tech, onchange }: { t: TicketDetail; tech: boolean; onchange: () => unknown } = $props();

	const pinned = $derived(t.events.filter((e) => e.data?.pinned === true));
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
	async function unpin(e: TicketEvent) {
		if (await attempt(() => api.put(`/tickets/${t.id}/events/${e.id}/pin`, { pinned: false }), 'Unpinned.')) onchange();
	}
	const excerpt = (s: string) => (s.length > 240 ? `${s.slice(0, 240).trimEnd()}…` : s);
	const kindLabel = (k: string) => ({ created: 'Request', reply: 'Reply', message: 'Message', note: 'Note', resolution: 'Resolution' })[k] ?? 'Entry';
</script>

{#if tech && (t.summary || pinned.length || editable)}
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
		{#if pinned.length}
			<ul class="border-warning/30 divide-warning/20 divide-y border-t" aria-label="Pinned entries">
				{#each pinned as e (e.id)}
					<li class="flex items-start gap-2 px-4 py-2 text-sm">
						<Pin class="text-warning mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
						<div class="min-w-0 flex-1">
							<p class="text-muted text-xs">
								{kindLabel(e.kind)} from {e.author_name}, <time datetime={e.created_at} title={datetime(e.created_at)}>{ago(e.created_at)}</time>
							</p>
							<p class="break-words whitespace-pre-wrap">{excerpt(e.body)}</p>
						</div>
						{#if editable}<IconButton size="sm" icon={PinOff} label="Unpin" onclick={() => unpin(e)} />{/if}
					</li>
				{/each}
			</ul>
		{/if}
	</section>
{/if}
