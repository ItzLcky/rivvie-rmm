<script lang="ts">
	import { tick, untrack } from 'svelte';
	import {
		Bold, ChevronDown, CircleCheck, Clock, Code, Eye, Forward, Italic, Link, List, ListOrdered, Paperclip, PenLine, Quote, Send, StickyNote, Table, X
	} from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { cx, oversized, plural } from '#lib/format.js';
	import { askCascade } from '#lib/servicedesk/core.svelte.js';
	import { articleLink, clearDraft, composerBus, loadDraft, saveDraft, type ComposeMode } from '#lib/servicedesk/comms.svelte.js';
	import { imageMarkdown, renderTicketMd } from '#lib/servicedesk/markdown.js';
	import { allowedStatuses } from '#lib/servicedesk/rules.js';
	import { DONE, isImage, ticketMeta } from '#lib/servicedesk/tickets.svelte.js';
	import { resource } from '#lib/resource.svelte.js';
	import { can, company, session } from '#lib/session.svelte.js';
	import { toast } from '#lib/toast.svelte.js';
	import type { CannedResponse, EventSent, KbArticle, Page, Priority, StatusCategory, Technician, Ticket, TicketAttachment, TicketDetail, TicketWorkflow } from '#lib/types.js';
	import type { TicketRef } from '#lib/work/types.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Menu, { type MenuItem } from '#lib/ui/Menu.svelte';
	import Modal from '#lib/ui/Modal.svelte';
	import Segmented from '#lib/ui/Segmented.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import LogTimeModal from '#lib/components/work/LogTimeModal.svelte';
	import AddressChips from './AddressChips.svelte';
	import '#lib/docs/doc.css';
	import '#lib/servicedesk/ticket-md.css';

	/**
	 * Writes on a ticket in Markdown: a reply to the client (with its CC list), an internal note,
	 * the resolution, or an email to someone outside the ticket (a vendor). Toolbar, preview,
	 * pasted or dropped images, `/` for canned responses and articles, `@` to mention a
	 * technician, `#` for another ticket; the draft is kept per ticket.
	 */
	let { t, onsent }: { t: TicketDetail; onsent: () => unknown } = $props();

	const canned = resource(() => (can('technician') ? api.get<CannedResponse[]>('/canned-responses') : Promise.resolve([])));
	let techs = $state<Technician[]>([]);
	let workflow = $state<TicketWorkflow | undefined>(undefined);
	$effect(() => {
		ticketMeta().then((m) => {
			techs = m.technicians;
			workflow = m.workflow;
		});
	});

	const draft = untrack(() => loadDraft(t.id));
	let mode = $state<ComposeMode>(draft?.mode ?? 'reply');
	let body = $state(draft?.body ?? '');
	let preview = $state(false);
	/** A resolution: whether the client sees (and is emailed) it. */
	let resolutionPublic = $state(true);
	/** A reply on a parent: copy it to each open child's contact. */
	let toChildren = $state(false);
	let toResources = $state(false);
	let cc = $state<string[]>(untrack(() => [...t.cc]));
	let fwdTo = $state<string[]>([]);
	let fwdCc = $state<string[]>([]);
	let files = $state<TicketAttachment[]>([]);
	let uploading = $state(false);
	let sending = $state(false);
	let dragging = $state(false);
	let fileInput = $state<HTMLInputElement | null>(null);
	let area = $state<HTMLTextAreaElement | null>(null);
	/** Technicians picked from the @ menu (sent if their name is still in the text). */
	let picked = $state<{ id: string; name: string }[]>([]);
	/** A macro's other actions, applied when the message goes out. */
	let macro = $state<{ priority: Priority | null; assign: 'me' | 'none' | null } | null>(null);
	let logging = $state<{ ticket: TicketRef; note: string } | null>(null);

	// Another ticket (the page reuses the component): start from its draft and CC list.
	let shownFor = untrack(() => t.id);
	$effect(() => {
		const id = t.id;
		if (id === shownFor) return;
		untrack(() => {
			shownFor = id;
			const d = loadDraft(id);
			mode = d?.mode ?? 'reply';
			body = d?.body ?? '';
			cc = [...t.cc];
			files = [];
			picked = [];
			composerBus.quote = [];
		});
	});
	// The CC list as saved, when it changes elsewhere (the properties panel).
	let lastCc = untrack(() => t.cc.join(','));
	$effect(() => {
		const now = t.cc.join(',');
		if (now !== lastCc) {
			lastCc = now;
			untrack(() => (cc = [...t.cc]));
		}
	});
	$effect(() => saveDraft(t.id, { mode, body }));

	// "Email this to someone" from the timeline.
	$effect(() => {
		if (!composerBus.seq) return;
		untrack(() => {
			if (composerBus.mode) mode = composerBus.mode;
			composerBus.mode = null;
			if (composerBus.insert) {
				const text = composerBus.insert;
				composerBus.insert = '';
				const at = area && document.activeElement === area ? undefined : body.length;
				insertAt(at === undefined || !body.trim() ? text : `${body.endsWith('\n') ? '' : '\n\n'}${text}`, at, at);
			}
			tick().then(() => {
				area?.focus();
				area?.scrollIntoView({ block: 'center', behavior: 'smooth' });
			});
		});
	});
	const quoted = $derived(composerBus.quote.map((id) => t.events.find((e) => e.id === id)).filter((e) => !!e));

	const modes: { value: ComposeMode; label: string }[] = [
		{ value: 'reply', label: 'Reply' },
		{ value: 'note', label: 'Internal note' },
		{ value: 'resolution', label: 'Resolution' },
		{ value: 'forward', label: 'Email someone' }
	];

	// --- editing ---------------------------------------------------------------------------------

	async function setText(next: string, selStart: number, selEnd = selStart) {
		body = next;
		await tick();
		area?.focus();
		area?.setSelectionRange(selStart, selEnd);
	}

	/** Wraps the selection (or a placeholder) in `before`/`after`. */
	function wrap(before: string, after: string, placeholder: string) {
		if (!area) return;
		preview = false;
		const { selectionStart: s, selectionEnd: e } = area;
		const sel = body.slice(s, e) || placeholder;
		setText(body.slice(0, s) + before + sel + after + body.slice(e), s + before.length, s + before.length + sel.length);
	}

	/** Puts `prefix` (or a counter) in front of each selected line. */
	function prefixLines(prefix: (i: number) => string) {
		if (!area) return;
		preview = false;
		const s = body.lastIndexOf('\n', area.selectionStart - 1) + 1;
		const e0 = body.indexOf('\n', area.selectionEnd);
		const e = e0 === -1 ? body.length : e0;
		const lines = body.slice(s, e).split('\n').map((l, i) => prefix(i) + l);
		const block = lines.join('\n');
		setText(body.slice(0, s) + block + body.slice(e), s + block.length);
	}

	function insertAt(text: string, from?: number, to?: number) {
		const s = from ?? area?.selectionStart ?? body.length;
		const e = to ?? area?.selectionEnd ?? s;
		setText(body.slice(0, s) + text + body.slice(e), s + text.length);
	}

	const tools: { label: string; icon: typeof Bold; key?: string; run: () => void }[] = [
		{ label: 'Bold', icon: Bold, key: 'b', run: () => wrap('**', '**', 'bold') },
		{ label: 'Italic', icon: Italic, key: 'i', run: () => wrap('_', '_', 'italic') },
		{ label: 'Bulleted list', icon: List, run: () => prefixLines(() => '- ') },
		{ label: 'Numbered list', icon: ListOrdered, run: () => prefixLines((i) => `${i + 1}. `) },
		{ label: 'Link', icon: Link, key: 'k', run: () => wrap('[', '](https://)', 'link text') },
		{ label: 'Code', icon: Code, run: () => (area && body.slice(area.selectionStart, area.selectionEnd).includes('\n') ? wrap('```\n', '\n```', 'code') : wrap('`', '`', 'code')) },
		{ label: 'Quote', icon: Quote, run: () => prefixLines(() => '> ') },
		{ label: 'Table', icon: Table, run: () => insertAt('\n| Column | Column |\n| --- | --- |\n|  |  |\n') }
	];

	// --- suggestions: / canned and articles, @ technicians, # tickets -------------------------------

	type Suggestion = { id: string; label: string; hint?: string; pick: () => void };
	let suggest = $state<{ kind: '/' | '@' | '#'; query: string; from: number; items: Suggestion[]; active: number } | null>(null);
	let suggestSeq = 0;
	const uid = $props.id();

	async function updateSuggestions() {
		if (!area || preview) return (suggest = null);
		const caret = area.selectionStart;
		if (caret !== area.selectionEnd) return (suggest = null);
		const before = body.slice(0, caret);
		const m = /(?:^|\s)([/#])([^\s/#]{0,40})$/.exec(before) ?? /(?:^|\s)(@)([\p{L}\p{N}._'-]*(?: [\p{L}\p{N}._'-]*)?)$/u.exec(before);
		if (!m) return (suggest = null);
		const kind = m[1] as '/' | '@' | '#';
		const query = m[2];
		const from = caret - query.length - 1;
		const seq = ++suggestSeq;
		const q = query.toLowerCase();
		let items: Suggestion[] = [];
		if (kind === '@') {
			items = techs
				.filter((x) => x.name.toLowerCase().includes(q))
				.slice(0, 8)
				.map((x) => ({ id: x.id, label: x.name, pick: () => pickTech(x, from, caret) }));
		} else if (kind === '/') {
			const c = (canned.data ?? [])
				.filter((x) => x.name.toLowerCase().includes(q))
				.slice(0, 6)
				.map((x) => ({ id: `c-${x.id}`, label: x.name, hint: 'Canned response', pick: () => insertCanned(x.id, from, caret) }));
			// Articles: those matching what's typed, else the ones suggested for this ticket (T5). A
			// public one can go in as a link; any one as its text.
			const list: { id: string; title: string; public: boolean }[] =
				q.length >= 2
					? await api.get<KbArticle[]>(`/kb?q=${encodeURIComponent(query)}`).catch(() => [] as KbArticle[])
					: await kbSuggested();
			const kb: Suggestion[] = list.slice(0, 4).flatMap((a) => [
				...(a.public ? [{ id: `kb-${a.id}`, label: a.title, hint: 'Article link', pick: () => insertArticle(a, 'link', from, caret) }] : []),
				{ id: `kbt-${a.id}`, label: a.title, hint: 'Article text', pick: () => insertArticle(a, 'content', from, caret) }
			]);
			items = [...c, ...kb];
		} else if (q.length >= 1) {
			const p = await api.get<Page<Ticket>>(`/tickets?view=all&limit=6&q=${encodeURIComponent(query)}`).catch(() => null);
			items = (p?.items ?? [])
				.filter((x) => x.id !== t.id)
				.map((x) => ({ id: x.id, label: `#${x.number}`, hint: x.subject, pick: () => insertAt(`#${x.number} `, from, caret) }));
		}
		if (seq !== suggestSeq) return;
		suggest = items.length ? { kind, query, from, items, active: 0 } : null;
	}

	// --- knowledge base articles (T5) ---------------------------------------------------------------
	let suggestedFor = '';
	let suggested: Promise<{ id: string; title: string; public: boolean }[]> = Promise.resolve([]);
	function kbSuggested() {
		if (suggestedFor !== t.id) {
			suggestedFor = t.id;
			suggested = api.get<{ id: string; title: string; public: boolean }[]>(`/tickets/${t.id}/kb-suggestions`).catch(() => []);
		}
		return suggested;
	}
	async function insertArticle(a: { id: string; title: string }, kind: 'link' | 'content', from: number, to: number) {
		if (kind === 'link') insertAt(articleLink(a), from, to);
		else {
			try {
				const full = await api.get<KbArticle>(`/kb/${a.id}`);
				insertAt(full.body ?? '', from, to);
			} catch (err) {
				toast.error(err);
				return;
			}
		}
		api.post(`/tickets/${t.id}/kb-uses`, { article_id: a.id, kind }).catch(() => {});
	}

	function pickTech(x: Technician, from: number, to: number) {
		if (!picked.some((p) => p.id === x.id)) picked = [...picked, { id: x.id, name: x.name }];
		insertAt(`@${x.name} `, from, to);
	}

	function choose(i: number) {
		const s = suggest?.items[i];
		suggest = null;
		s?.pick();
	}

	async function insertCanned(cid: string, from?: number, to?: number) {
		try {
			const r = await api.get<{ body: string; kind: 'reply' | 'note'; status_category: StatusCategory | null; priority: Priority | null; assign: 'me' | 'none' | null }>(
				`/tickets/${t.id}/canned/${cid}`
			);
			if (mode !== 'resolution' && mode !== 'forward') mode = r.kind;
			if (from !== undefined) insertAt(r.body, from, to);
			else body = body.trim() ? `${body.trimEnd()}\n\n${r.body}` : r.body;
			const st = r.status_category && t.statuses.find((x) => x.category === r.status_category && x.id !== t.status_id);
			if (st) thenStatus = st.id;
			macro = r.priority || r.assign ? { priority: r.priority, assign: r.assign } : null;
		} catch (err) {
			toast.error(err);
		}
	}

	function keydown(e: KeyboardEvent) {
		if (suggest) {
			if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
				e.preventDefault();
				const n = suggest.items.length;
				suggest.active = (suggest.active + (e.key === 'ArrowDown' ? 1 : n - 1)) % n;
				return;
			}
			if (e.key === 'Enter' || e.key === 'Tab') {
				e.preventDefault();
				choose(suggest.active);
				return;
			}
			if (e.key === 'Escape') {
				e.preventDefault();
				suggest = null;
				return;
			}
		}
		if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') return void send(e);
		if (e.ctrlKey || e.metaKey) {
			const tool = tools.find((x) => x.key === e.key.toLowerCase());
			if (tool) {
				e.preventDefault();
				tool.run();
			}
		}
	}

	// --- files ---------------------------------------------------------------------------------

	async function upload(list: FileList | File[] | null, inline = false) {
		const all = list ? [...list] : [];
		if (!all.length) return;
		// Checked here too, so a large file isn't sent only to be refused at the end.
		const tooBig = oversized(all, company.attachmentMaxMb);
		if (tooBig) {
			toast.error(tooBig);
			if (fileInput) fileInput.value = '';
			return;
		}
		uploading = true;
		try {
			const form = new FormData();
			for (const f of all) form.append('file', f);
			const r = await fetch(`/api/tickets/${t.id}/attachments`, { method: 'POST', body: form, credentials: 'same-origin' });
			const data = await r.json().catch(() => null);
			if (!r.ok) throw new Error(data?.error ?? (r.status === 413 ? `files are limited to ${company.attachmentMaxMb ?? 100} MB each` : r.statusText));
			const rows = data as TicketAttachment[];
			files = [...files, ...rows];
			const images = rows.filter((a) => inline && isImage(a));
			if (images.length) insertAt(images.map((a) => imageMarkdown(t.id, a)).join('\n') + '\n');
		} catch (err) {
			toast.error(err);
		} finally {
			uploading = false;
			if (fileInput) fileInput.value = '';
		}
	}

	function paste(e: ClipboardEvent) {
		const imgs = [...(e.clipboardData?.files ?? [])].filter((f) => f.type.startsWith('image/'));
		if (!imgs.length) return;
		e.preventDefault();
		upload(imgs, true);
	}

	function drop(e: DragEvent) {
		dragging = false;
		const list = e.dataTransfer?.files;
		if (!list?.length) return;
		e.preventDefault();
		upload(list, true);
	}

	// --- sending --------------------------------------------------------------------------------

	let thenStatus = $state('');
	const then = $derived(t.statuses.find((s) => s.id === thenStatus));

	async function send(e?: Event, opts: { statusId?: string; logTime?: boolean } = {}) {
		e?.preventDefault();
		if (!body.trim() && (!files.length || mode === 'resolution' || mode === 'forward')) return;
		const statusId = opts.statusId ?? (thenStatus || null);
		const st = t.statuses.find((s) => s.id === statusId);
		if (st?.require_resolution && !t.resolution && mode !== 'resolution') {
			toast.error(`${st.name} needs a resolution first: write it as a Resolution.`);
			return;
		}
		if (mode === 'forward' && !fwdTo.length) {
			toast.error('Add an address to send to.');
			return;
		}
		let cascade = false;
		if (mode !== 'forward' && st && DONE.includes(st.category) && t.open_children) {
			const c = await askCascade(t.open_children, st.name);
			if (c === null) return;
			cascade = c;
		}
		sending = true;
		const text = body;
		try {
			const mentions = picked.filter((p) => text.includes(`@${p.name}`)).map((p) => p.id);
			let r: EventSent;
			if (mode === 'forward') {
				r = await api.post<EventSent>(`/tickets/${t.id}/forward`, {
					to: fwdTo, cc: fwdCc, body: text, format: 'md', event_ids: quoted.map((q) => q.id), attachment_ids: files.map((f) => f.id)
				});
				if (statusId) await api.patch(`/tickets/${t.id}`, { status_id: statusId });
			} else {
				r = await api.post<EventSent>(`/tickets/${t.id}/events`, {
					kind: mode,
					body: text,
					format: 'md',
					attachment_ids: files.map((f) => f.id),
					status_id: statusId,
					...(mentions.length ? { mentions } : {}),
					...(mode === 'reply' ? { cc, to_resources: toResources && t.resources.length > 0 } : {}),
					...(mode === 'resolution' ? { public: resolutionPublic } : {}),
					...(cascade ? { cascade: true } : {}),
					...(mode === 'reply' && toChildren && t.open_children ? { to_children: true } : {})
				});
			}
			const sentMode = mode;
			toChildren = false;
			body = '';
			files = [];
			picked = [];
			thenStatus = '';
			preview = false;
			clearDraft(t.id);
			if (sentMode === 'forward') {
				composerBus.quote = [];
				fwdTo = [];
				fwdCc = [];
				mode = 'note';
			}
			if (macro) {
				const m = macro;
				macro = null;
				await api.patch(`/tickets/${t.id}`, {
					...(m.priority ? { priority: m.priority } : {}),
					...(m.assign ? { assignee_id: m.assign === 'me' ? session.user!.id : null } : {})
				});
			}
			toast.success(
				sentMode === 'note'
					? 'Note added.'
					: sentMode === 'resolution'
						? 'Resolution saved.'
						: sentMode === 'forward'
							? r.emailed ? 'Email sent.' : 'Recorded, not emailed: no mail server.'
							: r.emailed ? 'Reply sent.' : 'Reply added (not emailed: no address).'
			);
			if (opts.logTime) logging = { ticket: { id: t.id, number: t.number, subject: t.subject, client_id: t.client_id, client_name: t.client_name }, note: text.slice(0, 2000) };
			await onsent();
		} catch (err) {
			toast.error(err);
		} finally {
			sending = false;
		}
	}

	const sendLabel = $derived(mode === 'reply' ? 'Send reply' : mode === 'resolution' ? 'Save resolution' : mode === 'forward' ? 'Send email' : 'Add note');
	const sendIcon = $derived(mode === 'reply' ? Send : mode === 'resolution' ? CircleCheck : mode === 'forward' ? Forward : StickyNote);
	const empty = $derived(!body.trim() && (!files.length || mode === 'resolution' || mode === 'forward'));
	const moreItems = $derived<MenuItem[]>([
		{ heading: mode === 'reply' ? 'Send and set status' : mode === 'forward' ? 'Send and set status' : 'Save and set status' },
		...allowedStatuses(workflow, t.board_id, t.status_id, t.statuses, can('admin')).filter((s) => s.id !== t.status_id).map((s) => ({ label: s.name, onSelect: () => void send(undefined, { statusId: s.id }) })),
		{ separator: true },
		{ label: mode === 'note' ? 'Add and log time' : 'Send and log time', icon: Clock, onSelect: () => void send(undefined, { logTime: true }) }
	]);
	const previewHtml = $derived(preview ? renderTicketMd(body, { ticketId: t.id, mentions: picked.map((p) => p.name) }) : '');

	// --- signature ------------------------------------------------------------------------------

	let sigOpen = $state(false);
	let signature = $state('');
	let sigSaving = $state(false);
	async function openSignature() {
		sigOpen = true;
		try {
			signature = (await api.get<{ signature: string }>('/account/signature')).signature;
		} catch (err) {
			toast.error(err);
		}
	}
	async function saveSignature(e: SubmitEvent) {
		e.preventDefault();
		sigSaving = true;
		try {
			await api.put('/account/signature', { signature });
			toast.success('Signature saved.');
			sigOpen = false;
		} catch (err) {
			toast.error(err);
		} finally {
			sigSaving = false;
		}
	}
</script>

<form
	class={cx('card space-y-3 p-4', dragging && 'ring-accent ring-2')}
	onsubmit={(e) => send(e)}
	aria-label="Reply, add a note, resolve or email someone"
	ondragover={(e) => {
		if (e.dataTransfer?.types.includes('Files')) {
			e.preventDefault();
			dragging = true;
		}
	}}
	ondragleave={() => (dragging = false)}
	ondrop={drop}
>
	<div class="flex flex-wrap items-center justify-between gap-2">
		<Segmented label="Kind" value={mode} onchange={(v) => (mode = v)} options={modes} />
		<span class="text-muted text-xs">
			{#if mode === 'reply'}{#if !t.reply_to}<span class="text-warning">No address: recorded, not emailed</span>{:else}The client sees replies{/if}{:else if mode === 'resolution'}{resolutionPublic ? 'The client sees the resolution' : 'Only your team sees it'}{:else if mode === 'forward'}Their answer comes back as an internal message{:else}Only your team sees notes{/if}
		</span>
	</div>

	{#if mode === 'reply'}
		<div class="border-border divide-border divide-y rounded-md border text-sm">
			<div class="flex min-h-8 items-center gap-2 px-2 py-1">
				<span class="text-muted w-7 shrink-0 text-xs">To</span>
				<span class="min-w-0 truncate text-xs">{#if t.reply_to}{t.contact_name ?? t.requester_name ?? ''} &lt;{t.reply_to}&gt;{:else}<span class="text-muted">Nobody yet</span>{/if}</span>
			</div>
			<div class="flex min-h-8 items-center gap-2 px-2 py-1">
				<span class="text-muted w-7 shrink-0 text-xs">CC</span>
				<AddressChips bind:values={cc} label="Copy to" placeholder="Add CC" />
			</div>
		</div>
	{:else if mode === 'forward'}
		<div class="border-border divide-border divide-y rounded-md border text-sm">
			<div class="flex min-h-8 items-center gap-2 px-2 py-1">
				<span class="text-muted w-7 shrink-0 text-xs">To</span>
				<AddressChips bind:values={fwdTo} label="Send to" placeholder="vendor@example.com" />
			</div>
			<div class="flex min-h-8 items-center gap-2 px-2 py-1">
				<span class="text-muted w-7 shrink-0 text-xs">CC</span>
				<AddressChips bind:values={fwdCc} label="Copy to" placeholder="Add CC" />
			</div>
			{#if quoted.length}
				<div class="flex flex-wrap items-center gap-1.5 px-2 py-1.5">
					<span class="text-muted text-xs">Quoting</span>
					{#each quoted as q (q.id)}
						<span class="bg-sunken border-border inline-flex h-6 items-center gap-1 rounded-full border pr-0.5 pl-2 text-xs">
							{q.author_name}, {new Date(q.created_at).toLocaleDateString()}
							<button type="button" class="text-muted hover:text-fg hover:bg-hover inline-flex size-5 items-center justify-center rounded-full" aria-label="Don't quote this entry" onclick={() => (composerBus.quote = composerBus.quote.filter((x) => x !== q.id))}><X class="size-3" aria-hidden="true" /></button>
						</span>
					{/each}
				</div>
			{/if}
		</div>
	{/if}

	<div class="border-border overflow-hidden rounded-md border">
		<div class="border-border bg-sunken flex flex-wrap items-center gap-0.5 border-b px-1 py-0.5" role="toolbar" aria-label="Formatting">
			{#each tools as tool (tool.label)}
				<IconButton size="sm" icon={tool.icon} label={tool.key ? `${tool.label} (Ctrl+${tool.key.toUpperCase()})` : tool.label} onclick={tool.run} disabled={preview} />
			{/each}
			<IconButton size="sm" icon={Paperclip} label="Attach files" onclick={() => fileInput?.click()} />
			<span class="ml-auto flex items-center gap-0.5">
				<Button size="sm" variant="ghost" icon={PenLine} onclick={openSignature}>Signature</Button>
				<Button size="sm" variant="ghost" icon={Eye} aria-pressed={preview} onclick={() => (preview = !preview)}>{preview ? 'Write' : 'Preview'}</Button>
			</span>
		</div>
		{#if preview}
			<div class="doc-prose ticket-md min-h-32 px-3 py-2 text-sm" aria-label="Preview">
				{#if body.trim()}{@html previewHtml}{:else}<p class="text-muted">Nothing to preview.</p>{/if}
			</div>
		{:else}
			<div class="relative">
				<textarea
					bind:this={area}
					bind:value={body}
					rows={6}
					class={cx('block w-full resize-y bg-transparent px-3 py-2 text-sm outline-none placeholder:text-muted', mode === 'note' && 'bg-warning-soft/30', mode === 'resolution' && 'bg-success-soft/30')}
					aria-label={mode === 'reply' ? 'Reply' : mode === 'resolution' ? 'Resolution' : mode === 'forward' ? 'Email' : 'Note'}
					placeholder={mode === 'reply' ? `Reply to ${t.contact_name ?? (t.requester_name || 'the client')}…  / for responses, @ to mention, # for a ticket` : mode === 'resolution' ? 'What fixed it…' : mode === 'forward' ? 'What you need from them…' : 'Notes for your team…  @ to mention someone'}
					aria-autocomplete="list"
					aria-controls={suggest ? `${uid}-suggest` : undefined}
					aria-activedescendant={suggest ? `${uid}-s-${suggest.active}` : undefined}
					onkeydown={keydown}
					oninput={updateSuggestions}
					onclick={updateSuggestions}
					onblur={() => setTimeout(() => (suggest = null), 150)}
					onpaste={paste}
				></textarea>
				{#if suggest}
					<ul id="{uid}-suggest" role="listbox" aria-label={suggest.kind === '@' ? 'Technicians' : suggest.kind === '#' ? 'Tickets' : 'Responses and articles'} class="bg-raised border-border shadow-pop absolute right-2 bottom-2 left-2 z-20 max-h-56 overflow-auto rounded-md border py-1 text-sm sm:right-auto sm:w-80">
						{#each suggest.items as s, i (s.id)}
							<li
								id="{uid}-s-{i}"
								role="option"
								aria-selected={i === suggest.active}
								class={cx('flex cursor-pointer items-baseline gap-2 px-3 py-1.5', i === suggest.active && 'bg-hover')}
								onmousedown={(e) => {
									e.preventDefault();
									choose(i);
								}}
							>
								<span class="truncate">{s.label}</span>{#if s.hint}<span class="text-muted ml-auto shrink-0 truncate text-xs">{s.hint}</span>{/if}
							</li>
						{/each}
					</ul>
				{/if}
			</div>
		{/if}
	</div>

	{#if files.length}
		<ul class="flex flex-wrap gap-1.5" aria-label="Attached">
			{#each files as f (f.id)}
				<li class="bg-sunken border-border inline-flex h-7 items-center gap-1 rounded-md border pr-1 pl-2 text-xs">
					<Paperclip class="size-3.5" aria-hidden="true" />{f.name}
					<button type="button" class="text-muted hover:text-fg rounded px-1" aria-label="Don't attach {f.name}" onclick={() => (files = files.filter((x) => x.id !== f.id))}>×</button>
				</li>
			{/each}
		</ul>
	{/if}
	{#if mode === 'resolution' || (mode === 'reply' && (t.open_children || t.resources.length))}
		<div class="flex flex-wrap gap-x-4 gap-y-2 text-sm">
			{#if mode === 'resolution'}<Checkbox bind:checked={resolutionPublic}>The client sees it</Checkbox>{/if}
			{#if mode === 'reply' && t.resources.length}<Checkbox bind:checked={toResources}>Also send to {plural(t.resources.length, 'resource')}</Checkbox>{/if}
			{#if mode === 'reply' && t.open_children}<Checkbox bind:checked={toChildren}>Also send to the {plural(t.open_children, 'open child ticket')}</Checkbox>{/if}
		</div>
	{/if}
	{#if then?.require_resolution && !t.resolution && mode !== 'resolution'}
		<p class="text-warning text-xs" role="status">{then.name} needs a resolution first: write it as a Resolution.</p>
	{/if}
	<div class="flex flex-wrap items-center gap-2">
		<input bind:this={fileInput} type="file" multiple class="sr-only" aria-label="Attach files" tabindex="-1" onchange={(e) => upload(e.currentTarget.files)} />
		{#if canned.data?.length}
			<Menu label="Insert a canned response" align="start" items={canned.data.map((c) => ({ label: c.name, onSelect: () => void insertCanned(c.id) }))}>
				{#snippet trigger(props)}<Button {...props} size="sm" variant="ghost">Responses</Button>{/snippet}
			</Menu>
		{/if}
		{#if uploading}<span class="text-muted text-xs" role="status">Uploading…</span>{/if}
		<div class="ml-auto flex items-center">
			<Button variant="primary" type="submit" icon={sendIcon} loading={sending} disabled={empty} title="Ctrl+Enter" class="rounded-r-none">{sendLabel}</Button>
			<Menu label="More ways to send" items={moreItems}>
				{#snippet trigger(props)}
					<Button {...props} variant="primary" icon={ChevronDown} disabled={empty || sending} class="border-l-accent-fg/20 rounded-l-none border-l px-2" aria-label="More ways to send"></Button>
				{/snippet}
			</Menu>
		</div>
	</div>
</form>

{#if sigOpen}
	<Modal title="Your signature" description="Added under your replies. Markdown; {'{{technician.name}}'} and {'{{company.name}}'} work too." onclose={() => (sigOpen = false)}>
		<form id="sig-form" onsubmit={saveSignature}>
			<Textarea aria-label="Signature" rows={5} bind:value={signature} placeholder="Sam Smith&#10;Service desk · 0123 456 789" maxlength={2000} />
		</form>
		{#snippet footer()}
			<Button variant="ghost" onclick={() => (sigOpen = false)}>Cancel</Button>
			<Button variant="primary" type="submit" form="sig-form" loading={sigSaving}>Save</Button>
		{/snippet}
	</Modal>
{/if}

{#if logging}
	<LogTimeModal ticket={logging.ticket} note={logging.note} onclose={() => (logging = null)} />
{/if}
