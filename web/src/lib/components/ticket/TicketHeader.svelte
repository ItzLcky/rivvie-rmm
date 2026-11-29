<script lang="ts">
	import {
		BookOpen,
		ChevronLeft,
		ChevronRight,
		Copy,
		Eye,
		EyeOff,
		FolderKanban,
		GitMerge,
		Link,
		Link2,
		MonitorSmartphone,
		Pencil,
		Phone,
		Printer,
		Repeat,
		Scissors,
		ShieldCheck,
		TriangleAlert,
		UserCheck,
		Users
	} from '@lucide/svelte';
	import { cx } from '#lib/format.js';
	import { priorities, ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { names, severityTone } from '#lib/servicedesk/workspace.svelte.js';
	import { session } from '#lib/session.svelte.js';
	import { toast } from '#lib/toast.svelte.js';
	import type { PresenceViewer, Ticket, TicketDetail, TicketWorkflow } from '#lib/types.js';
	import Badge, { toneClasses } from '#lib/ui/Badge.svelte';
	import Breadcrumbs from '#lib/ui/Breadcrumbs.svelte';
	import Button from '#lib/ui/Button.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Menu, { type MenuItem } from '#lib/ui/Menu.svelte';
	import Avatar from './Avatar.svelte';
	import PriorityBadge from './PriorityBadge.svelte';
	import SlaBadge from './SlaBadge.svelte';
	import StatusButton from './StatusButton.svelte';

	export type HeaderAction = 'merge' | 'split' | 'link' | 'parent' | 'recurring' | 'approval' | 'kb' | 'project';

	/**
	 * The ticket page's header: number and subject (edited in place), status, priority, the
	 * nearest SLA deadline, owner and resources, who else is here, Follow and the actions menu;
	 * previous / next through the list it was opened from; the merged, triage and alert-note banners.
	 */
	let {
		t,
		tech,
		others = [],
		nav = null,
		workflow,
		onpatch,
		onstatus,
		onfollow,
		onaction
	}: {
		t: TicketDetail;
		tech: boolean;
		/** Other people on the ticket now (presence). */
		others?: PresenceViewer[];
		nav?: { prev: Ticket | null; next: Ticket | null; position: number; total: number } | null;
		/** Board transitions, for the status button. */
		workflow?: TicketWorkflow;
		onpatch: (body: Record<string, unknown>, done?: string) => void;
		onstatus: (statusId: string) => void;
		onfollow: (on: boolean) => void;
		onaction: (a: HeaderAction) => void;
	} = $props();

	const editable = $derived(tech && !t.merged_into);

	// Subject, edited in place: click (or Enter on) the title, Enter saves, Escape cancels.
	let editing = $state(false);
	let draft = $state('');
	function startEdit() {
		draft = t.subject;
		editing = true;
	}
	function saveSubject() {
		if (!editing) return;
		editing = false;
		const s = draft.trim();
		if (s && s !== t.subject) onpatch({ subject: s }, 'Subject changed.');
	}
	function focus(el: HTMLInputElement) {
		el.focus();
		el.select();
	}

	const link = () => `${location.origin}/tickets/${t.id}`;
	const menu = $derived<MenuItem[]>([
		{ label: 'Copy link', icon: Link, onSelect: () => navigator.clipboard?.writeText(link()).then(() => toast.success('Link copied.')) },
		{ label: 'Copy ticket number', icon: Copy, onSelect: () => navigator.clipboard?.writeText(ticketNumber(t.number)).then(() => toast.success('Copied.')) },
		{ label: 'Print', icon: Printer, onSelect: () => window.print() },
		...(editable
			? ([
					{ separator: true },
					{ label: 'Link a ticket…', icon: Link2, onSelect: () => onaction('link') },
					...(!t.parent_id && !t.children.length ? [{ label: 'Make a child of…', icon: Users, onSelect: () => onaction('parent') }] : []),
					{ label: 'Merge into another ticket…', icon: GitMerge, onSelect: () => onaction('merge') },
					{ label: 'Split off an entry…', icon: Scissors, onSelect: () => onaction('split') },
					...(t.client_id ? [{ label: 'Make recurring…', icon: Repeat, onSelect: () => onaction('recurring') }] : []),
					...(t.approval_state === 'none' ? [{ label: 'Ask for approval…', icon: ShieldCheck, onSelect: () => onaction('approval') }] : []),
					{ separator: true },
					{ label: 'Turn into a knowledge base article', icon: BookOpen, onSelect: () => onaction('kb') },
					...(t.client_id ? [{ label: 'Add to a project…', icon: FolderKanban, onSelect: () => onaction('project') }] : [])
				] as MenuItem[])
			: [])
	]);
	const priorityMenu = $derived<MenuItem[]>(priorities.map((p) => ({ label: p.label, disabled: p.value === t.priority, onSelect: () => onpatch({ priority: p.value }) })));
</script>

<header class="mb-4 print:mb-2">
	<div class="flex items-center justify-between gap-3">
		<Breadcrumbs
			items={[
				{ label: 'Tickets', href: '/tickets' },
				...(t.client_id ? [{ label: t.client_name ?? '', href: `/clients/${t.client_id}?tab=tickets` }] : [{ label: 'Triage', href: '/tickets?view=triage' }]),
				{ label: ticketNumber(t.number) }
			]}
		/>
		{#if nav}
			<nav class="-my-1 flex shrink-0 items-center gap-1 print:hidden" aria-label="Tickets in your list">
				<span class="text-muted text-xs tabular">{nav.position} of {nav.total}</span>
				<IconButton size="sm" icon={ChevronLeft} label={nav.prev ? `Previous: ${ticketNumber(nav.prev.number)}` : 'No previous ticket'} href={nav.prev ? `/tickets/${nav.prev.id}` : undefined} disabled={!nav.prev} />
				<IconButton size="sm" icon={ChevronRight} label={nav.next ? `Next: ${ticketNumber(nav.next.number)}` : 'No next ticket'} href={nav.next ? `/tickets/${nav.next.id}` : undefined} disabled={!nav.next} />
			</nav>
		{/if}
	</div>

	<div class="flex min-w-0 items-start gap-2">
		{#if editing}
			<form
				class="flex min-w-0 flex-1 gap-2"
				onsubmit={(e) => {
					e.preventDefault();
					saveSubject();
				}}
			>
				<Input aria-label="Subject" class="h-10 min-w-0 flex-1 text-lg font-semibold" bind:value={draft} maxlength={300} onkeydown={(e) => e.key === 'Escape' && (editing = false)} onblur={saveSubject} {@attach focus} />
			</form>
		{:else}
			<h1 class="min-w-0 text-[1.75rem] leading-tight break-words">
				<span class="text-muted mr-1.5 font-mono text-lg font-normal">{ticketNumber(t.number)}</span>{t.subject}
			</h1>
			{#if editable}<IconButton icon={Pencil} size="sm" label="Edit subject" class="mt-1.5 print:hidden" onclick={startEdit} />{/if}
		{/if}
	</div>

	<div class="mt-3 flex flex-wrap items-center gap-x-3 gap-y-2">
		{#if editable}
			<StatusButton {t} {workflow} {onstatus} />
			<Menu items={priorityMenu} label="Change priority">
				{#snippet trigger(props)}<button {...props} type="button" class="cursor-pointer rounded-full" title="Change priority"><PriorityBadge priority={t.priority} long /></button>{/snippet}
			</Menu>
		{:else}
			<Badge>{t.status_name}</Badge>
			<PriorityBadge priority={t.priority} long />
		{/if}
		<SlaBadge ticket={t} />
		{#if t.source === 'agent'}<Badge icon={MonitorSmartphone} title="Asked for through the tray app on the linked device">From device</Badge>{/if}
		{#if t.source === 'phone'}<Badge icon={Phone}>Phone call</Badge>{/if}
		{#if !t.client_id}<Badge tone="warning">Triage</Badge>{/if}

		<div class="flex items-center gap-2" aria-label="People">
			{#if t.assignee_name}
				<Avatar name={t.assignee_name} note="owner" />
			{:else}
				<span class="text-muted text-sm">Unassigned</span>
			{/if}
			{#if t.resources.length}
				<span class="flex -space-x-1.5">{#each t.resources as r (r.id)}<Avatar name={r.name} note="resource" size="sm" />{/each}</span>
			{/if}
		</div>

		{#if others.length}
			<span class="border-border flex items-center gap-1.5 border-l pl-3 text-xs" role="status">
				<span class="flex -space-x-1.5">{#each others as v (v.user_id)}<Avatar name={v.name} note={v.state === 'replying' ? 'replying now' : 'viewing now'} size="sm" live />{/each}</span>
				<span class="text-muted">{names(others)} {others.length === 1 ? 'is' : 'are'} here</span>
			</span>
		{/if}

		{#if tech}
			<div class="ml-auto flex items-center gap-2 print:hidden">
				{#if editable && t.assignee_id !== session.user?.id}<Button size="sm" icon={UserCheck} onclick={() => onpatch({ assignee_id: session.user!.id }, 'Assigned to you.')}>Assign to me</Button>{/if}
				<Button size="sm" variant="ghost" icon={t.following ? EyeOff : Eye} aria-pressed={t.following} onclick={() => onfollow(!t.following)}>{t.following ? 'Following' : 'Follow'}</Button>
				<Menu items={menu} label="Ticket actions" />
			</div>
		{/if}
	</div>
</header>

{#if t.merged_into}
	<p class="border-border bg-sunken mb-4 rounded-md border px-3 py-2 text-sm">
		Merged into <a class="link" href="/tickets/{t.merged_into}">{ticketNumber(t.merged_into_number ?? 0)}</a>; its history continues there.
	</p>
{:else if !t.client_id}
	<p class="border-warning/40 bg-warning-soft text-warning mb-4 rounded-md border px-3 py-2 text-sm">
		From an unknown sender ({t.requester_email || 'no address'}). Choose a client to file it; add them as a contact so their next mail is filed automatically.
	</p>
{/if}
{#if t.alert_notes.length}
	<ul class="mb-4 space-y-2" aria-label="Alert notes for {t.client_name}">
		{#each t.alert_notes as n (n.id)}
			<li class={cx('flex items-start gap-2 rounded-md border px-3 py-2 text-sm', toneClasses[severityTone[n.severity]], 'border-current/25')}>
				<TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
				<span class="min-w-0 flex-1 break-words">{n.body}</span>
			</li>
		{/each}
	</ul>
{/if}
