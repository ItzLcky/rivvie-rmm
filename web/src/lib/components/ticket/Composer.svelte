<script lang="ts">
	import { CircleCheck, Paperclip, Send, StickyNote } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { cx, oversized, plural } from '#lib/format.js';
	import { askCascade } from '#lib/servicedesk/core.svelte.js';
	import { DONE } from '#lib/servicedesk/tickets.svelte.js';
	import { resource } from '#lib/resource.svelte.js';
	import { can, company, session } from '#lib/session.svelte.js';
	import { toast } from '#lib/toast.svelte.js';
	import type { CannedResponse, Priority, StatusCategory, TicketAttachment, TicketDetail } from '#lib/types.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Segmented from '#lib/ui/Segmented.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	/** Reply to the client, add an internal note or write the resolution, with attachments, canned responses and a status to move to. */
	let { t, onsent }: { t: TicketDetail; onsent: () => unknown } = $props();

	const canned = resource(() => (can('technician') ? api.get<CannedResponse[]>('/canned-responses') : Promise.resolve([])));

	let mode = $state<'reply' | 'note' | 'resolution'>('reply');
	/** A resolution: whether the client sees (and is emailed) it. */
	let resolutionPublic = $state(true);
	/** A reply on a parent: copy it to each open child's contact. */
	let toChildren = $state(false);
	const then = $derived(t.statuses.find((s) => s.id === thenStatus));
	let body = $state('');
	let thenStatus = $state('');
	let files = $state<TicketAttachment[]>([]);
	let uploading = $state(false);
	let sending = $state(false);
	let fileInput = $state<HTMLInputElement | null>(null);
	/** A macro's other actions, applied when the message goes out. */
	let macro = $state<{ priority: Priority | null; assign: 'me' | 'none' | null } | null>(null);

	async function insertCanned(cid: string) {
		if (!cid) return;
		try {
			const r = await api.get<{ body: string; kind: 'reply' | 'note'; status_category: StatusCategory | null; priority: Priority | null; assign: 'me' | 'none' | null }>(
				`/tickets/${t.id}/canned/${cid}`
			);
			mode = r.kind;
			body = body.trim() ? `${body.trimEnd()}\n\n${r.body}` : r.body;
			const st = r.status_category && t.statuses.find((x) => x.category === r.status_category && x.id !== t.status_id);
			if (st) thenStatus = st.id;
			macro = r.priority || r.assign ? { priority: r.priority, assign: r.assign } : null;
		} catch (err) {
			toast.error(err);
		}
	}

	async function upload(list: FileList | null) {
		if (!list?.length) return;
		// Checked here too, so a large file isn't sent only to be refused at the end.
		const tooBig = oversized(list, company.attachmentMaxMb);
		if (tooBig) {
			toast.error(tooBig);
			if (fileInput) fileInput.value = '';
			return;
		}
		uploading = true;
		try {
			const form = new FormData();
			for (const f of list) form.append('file', f);
			const r = await fetch(`/api/tickets/${t.id}/attachments`, { method: 'POST', body: form, credentials: 'same-origin' });
			const data = await r.json().catch(() => null);
			if (!r.ok) throw new Error(data?.error ?? (r.status === 413 ? `files are limited to ${company.attachmentMaxMb ?? 100} MB each` : r.statusText));
			files = [...files, ...(data as TicketAttachment[])];
		} catch (err) {
			toast.error(err);
		} finally {
			uploading = false;
			if (fileInput) fileInput.value = '';
		}
	}

	async function send(e?: Event) {
		e?.preventDefault();
		if (!body.trim() && (!files.length || mode === 'resolution')) return;
		let cascade = false;
		if (then && DONE.includes(then.category) && t.open_children) {
			const c = await askCascade(t.open_children, then.name);
			if (c === null) return;
			cascade = c;
		}
		sending = true;
		try {
			const r = await api.post<{ emailed: boolean }>(`/tickets/${t.id}/events`, {
				kind: mode,
				body,
				attachment_ids: files.map((f) => f.id),
				status_id: thenStatus || null,
				...(mode === 'resolution' ? { public: resolutionPublic } : {}),
				...(cascade ? { cascade: true } : {}),
				...(mode === 'reply' && toChildren && t.open_children ? { to_children: true } : {})
			});
			toChildren = false;
			body = '';
			files = [];
			thenStatus = '';
			if (macro) {
				const m = macro;
				macro = null;
				await api.patch(`/tickets/${t.id}`, {
					...(m.priority ? { priority: m.priority } : {}),
					...(m.assign ? { assignee_id: m.assign === 'me' ? session.user!.id : null } : {})
				});
			}
			toast.success(
				mode === 'note' ? 'Note added.' : mode === 'resolution' ? 'Resolution saved.' : r.emailed ? 'Reply sent.' : 'Reply added (not emailed: no address).'
			);
			await onsent();
		} catch (err) {
			toast.error(err);
		} finally {
			sending = false;
		}
	}

	function keydown(e: KeyboardEvent) {
		if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') send(e);
	}
</script>

<form class="card space-y-3 p-4" onsubmit={send} aria-label="Reply, add a note or resolve">
	<div class="flex flex-wrap items-center justify-between gap-2">
		<div class="flex flex-wrap items-center gap-2">
			<Segmented label="Kind" value={mode} onchange={(v) => (mode = v)} options={[{ value: 'reply', label: 'Reply' }, { value: 'note', label: 'Internal note' }, { value: 'resolution', label: 'Resolution' }]} />
			{#if canned.data?.length}
				<Select
					aria-label="Insert a canned response"
					class="h-8 w-auto"
					value=""
					onchange={(e) => {
						insertCanned(e.currentTarget.value);
						e.currentTarget.value = '';
					}}
					options={[{ value: '', label: 'Insert response…' }, ...canned.data.map((c) => ({ value: c.id, label: c.name }))]}
				/>
			{/if}
		</div>
		<span class="text-muted text-xs">
			{#if mode === 'reply'}{#if t.reply_to}Emailed to {t.reply_to}{:else}<span class="text-warning">No address: recorded, not emailed</span>{/if}{:else if mode === 'resolution'}{resolutionPublic ? 'The client sees the resolution' : 'Only your team sees it'}{:else}Only your team sees notes{/if}
		</span>
	</div>
	<Textarea
		aria-label={mode === 'reply' ? 'Reply' : mode === 'resolution' ? 'Resolution' : 'Note'}
		rows={5}
		bind:value={body}
		onkeydown={keydown}
		placeholder={mode === 'reply' ? `Reply to ${t.contact_name ?? (t.requester_name || 'the client')}…` : mode === 'resolution' ? 'What fixed it…' : 'Notes for your team…'}
		class={cx(mode === 'note' && 'bg-warning-soft/30', mode === 'resolution' && 'bg-success-soft/30')}
	/>
	{#if files.length}
		<ul class="flex flex-wrap gap-1.5">
			{#each files as f (f.id)}
				<li class="bg-sunken border-border inline-flex h-7 items-center gap-1 rounded-md border pr-1 pl-2 text-xs">
					<Paperclip class="size-3.5" />{f.name}
					<button type="button" class="text-muted hover:text-fg rounded px-1" aria-label="Don't attach {f.name}" onclick={() => (files = files.filter((x) => x.id !== f.id))}>×</button>
				</li>
			{/each}
		</ul>
	{/if}
	{#if mode === 'resolution' || (mode === 'reply' && t.open_children)}
		<div class="flex flex-wrap gap-x-4 gap-y-2 text-sm">
			{#if mode === 'resolution'}<Checkbox bind:checked={resolutionPublic}>The client sees it</Checkbox>{/if}
			{#if mode === 'reply' && t.open_children}<Checkbox bind:checked={toChildren}>Also send to the {plural(t.open_children, 'open child ticket')}</Checkbox>{/if}
		</div>
	{/if}
	{#if then?.require_resolution && !t.resolution && mode !== 'resolution'}
		<p class="text-warning text-xs" role="status">{then.name} needs a resolution first: write it as a Resolution.</p>
	{/if}
	<div class="flex flex-wrap items-center gap-2">
		<input bind:this={fileInput} type="file" multiple class="sr-only" id="ticket-files" aria-label="Attach files" tabindex="-1" onchange={(e) => upload(e.currentTarget.files)} />
		<Button size="sm" variant="ghost" icon={Paperclip} loading={uploading} onclick={() => fileInput?.click()}>Attach</Button>
		<div class="ml-auto flex flex-wrap items-center gap-2">
			<Select
				aria-label="Then set status"
				class="h-8 w-auto"
				bind:value={thenStatus}
				options={[{ value: '', label: 'Keep status' }, ...t.statuses.filter((s) => s.id !== t.status_id).map((s) => ({ value: s.id, label: `and set ${s.name}` }))]}
			/>
			<Button variant="primary" type="submit" icon={mode === 'reply' ? Send : mode === 'resolution' ? CircleCheck : StickyNote} loading={sending} disabled={!body.trim() && (!files.length || mode === 'resolution')} title="Ctrl+Enter">
				{mode === 'reply' ? 'Send reply' : mode === 'resolution' ? 'Save resolution' : 'Add note'}
			</Button>
		</div>
	</div>
</form>
