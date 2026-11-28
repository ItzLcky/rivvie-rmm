<script lang="ts">
	import { Eye, Mail, Pencil, RotateCcw, Send } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { confirmAction } from '#lib/confirm.svelte.js';
	import { resource } from '#lib/resource.svelte.js';
	import { attempt, toast } from '#lib/toast.svelte.js';
	import type { EmailPreview, EmailSettings, EmailTemplate } from '#lib/types.js';
	import Async from '#lib/ui/Async.svelte';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Modal from '#lib/ui/Modal.svelte';
	import Switch from '#lib/ui/Switch.svelte';

	/** The wording of every ticket email: edit, preview against a real ticket, send a test, reset. */
	const res = resource(() => api.get<EmailSettings>('/settings/email'));

	type Draft = { t: EmailTemplate; subject: string; body: string; enabled: boolean };
	let draft = $state<Draft | null>(null);
	let saving = $state(false);
	let area = $state<HTMLTextAreaElement | null>(null);
	let ticket = $state('');
	let shown = $state<EmailPreview | null>(null);
	let previewing = $state(false);
	let testing = $state(false);

	function edit(t: EmailTemplate) {
		draft = { t, subject: t.subject, body: t.body_md, enabled: t.enabled };
		shown = null;
	}

	function insertVar(name: string) {
		if (!draft || !area) return;
		const s = area.selectionStart;
		const e = area.selectionEnd;
		const v = `{{${name}}}`;
		draft.body = draft.body.slice(0, s) + v + draft.body.slice(e);
		requestAnimationFrame(() => {
			area?.focus();
			area?.setSelectionRange(s + v.length, s + v.length);
		});
	}

	const payload = (d: Draft) => ({ event: d.t.event, subject: d.subject, body_md: d.body, ...(ticket.trim() ? { ticket: ticket.trim() } : {}) });

	async function preview() {
		if (!draft) return;
		previewing = true;
		try {
			shown = await api.post<EmailPreview>('/settings/email/preview', payload(draft));
		} catch (err) {
			toast.error(err);
		} finally {
			previewing = false;
		}
	}

	async function test() {
		if (!draft) return;
		testing = true;
		try {
			const r = await api.post<{ to: string }>('/settings/email/test', payload(draft));
			toast.success(`Test sent to ${r.to}.`);
		} catch (err) {
			toast.error(err);
		} finally {
			testing = false;
		}
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		const d = draft!;
		saving = true;
		const ok = await attempt(() => api.put(`/settings/email/templates/${d.t.event}`, { subject: d.subject, body_md: d.body, enabled: d.enabled }), `${d.t.label} saved.`);
		saving = false;
		if (ok) {
			draft = null;
			res.reload();
		}
	}

	async function reset(t: EmailTemplate) {
		const ok = await confirmAction({ title: `Reset ${t.label}?`, message: 'It goes back to the built-in wording.', confirmLabel: 'Reset' });
		if (ok && (await attempt(() => api.del(`/settings/email/templates/${t.event}`), `${t.label} reset.`))) {
			draft = null;
			res.reload();
		}
	}

	const groups = [
		{ reader: 'client', title: 'To clients and others', hint: 'Threaded on the ticket, with its number in the subject.' },
		{ reader: 'staff', title: 'To technicians', hint: 'Each person can turn these off under Account → Notifications.' }
	] as const;
</script>

<Async {res}>
	{#snippet children(s)}
		<div class="space-y-4">
			{#each groups as g (g.reader)}
				<section class="card" aria-labelledby="tpl-{g.reader}">
					<header class="border-border border-b px-5 py-3">
						<h2 id="tpl-{g.reader}" class="font-semibold">{g.title}</h2>
						<p class="text-muted text-xs">{g.hint}</p>
					</header>
					<ul class="divide-border divide-y">
						{#each s.templates.filter((t) => t.reader === g.reader) as t (t.event)}
							<li class="flex items-center gap-3 px-5 py-3 text-sm">
								<Mail class="text-muted size-4 shrink-0" aria-hidden="true" />
								<div class="min-w-0 flex-1">
									<div class="flex flex-wrap items-center gap-1.5 font-medium">
										{t.label}
										{#if t.customized}<Badge tone="info">Edited</Badge>{/if}
										{#if !t.enabled}<Badge tone="warning">Off</Badge>{/if}
									</div>
									<div class="text-muted truncate text-xs">{t.subject}</div>
								</div>
								<Button size="sm" variant="ghost" icon={Pencil} onclick={() => edit(t)} aria-label="Edit {t.label}">Edit</Button>
							</li>
						{/each}
					</ul>
				</section>
			{/each}
		</div>

		{#if draft}
			<Modal title={draft.t.label} onclose={() => (draft = null)} size="xl">
				<form id="tpl-form" class="grid gap-4 lg:grid-cols-2" onsubmit={save}>
					<div class="min-w-0 space-y-3">
						<Field label="Subject" id="tpl-subject" required hint={draft.t.reader === 'client' ? 'The ticket number is added if you leave it out.' : undefined}>
							<Input id="tpl-subject" bind:value={draft.subject} required maxlength={300} />
						</Field>
						<Field label="Message (Markdown)" id="tpl-body" required>
							<textarea id="tpl-body" bind:this={area} class="control min-h-64 w-full font-mono text-xs" bind:value={draft.body} required maxlength={20000}></textarea>
						</Field>
						<div>
							<p class="label">Insert a variable</p>
							<div class="flex flex-wrap gap-1">
								{#each [...draft.t.extra, ...s.common_vars] as v (v)}
									<button type="button" class="bg-sunken border-border hover:bg-hover h-6 rounded border px-1.5 font-mono text-[11px]" onclick={() => insertVar(v)}>{v}</button>
								{/each}
							</div>
						</div>
						<Switch bind:checked={draft.enabled}>Send this email</Switch>
						{#if !draft.enabled && (draft.t.event === 'reply' || draft.t.event === 'survey' || draft.t.event === 'forward')}
							<p class="text-muted text-xs">This one still goes out when it's needed, with the built-in wording.</p>
						{/if}
					</div>
					<div class="min-w-0 space-y-2">
						<div class="flex flex-wrap items-end gap-2">
							<Field label="Preview with ticket" id="tpl-ticket" class="min-w-0 flex-1" hint="Leave empty for sample values.">
								<Input id="tpl-ticket" bind:value={ticket} placeholder="T-10423" />
							</Field>
							<Button icon={Eye} loading={previewing} onclick={preview} class="mb-5">Preview</Button>
						</div>
						{#if shown}
							<p class="text-sm"><span class="text-muted">Subject:</span> {shown.subject}</p>
							<iframe title="Email preview" sandbox="" srcdoc={shown.html} class="border-border h-96 w-full rounded-md border bg-white"></iframe>
						{:else}
							<div class="border-border text-muted flex h-40 items-center justify-center rounded-md border border-dashed text-sm">Preview the email here.</div>
						{/if}
					</div>
				</form>
				{#snippet footer()}
					{#if draft?.t.customized}<Button variant="ghost" icon={RotateCcw} onclick={() => reset(draft!.t)} class="mr-auto">Reset to built-in</Button>{/if}
					<Button icon={Send} loading={testing} onclick={test}>Send test to me</Button>
					<Button onclick={() => (draft = null)}>Cancel</Button>
					<Button variant="primary" type="submit" form="tpl-form" loading={saving}>Save</Button>
				{/snippet}
			</Modal>
		{/if}
	{/snippet}
</Async>
