<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { ArrowLeft, BookOpen, ChevronRight, ExternalLink, MessageSquareText, Send } from '@lucide/svelte';
	import { cx } from '#lib/format.js';
	import { portal, qs } from '#lib/portal/api.js';
	import { formWith, ticketNumber, urgencies, type Urgency } from '#lib/portal/format.js';
	import AnswerInput from '#lib/portal/AnswerInput.svelte';
	import FilePicker from '#lib/portal/FilePicker.svelte';
	import { requestIcon } from '#lib/portal/icons.js';
	import type { CatalogForm, KbSummary } from '#lib/portal/types.js';
	import { toast } from '#lib/toast.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import ErrorState from '#lib/ui/ErrorState.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Skeleton from '#lib/ui/Skeleton.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	// --- the catalog ---------------------------------------------------------------------------
	let forms = $state<CatalogForm[] | null>(null);
	let loadError = $state('');
	async function loadCatalog() {
		loadError = '';
		try {
			forms = await portal.get<CatalogForm[]>('/catalog');
		} catch (e) {
			loadError = e instanceof Error ? e.message : String(e);
		}
	}
	$effect(() => {
		loadCatalog();
	});

	/** `?form=<id>`, or `other` for a request that fits no card. With no cards there's only the plain form. */
	const chosenId = $derived(page.url.searchParams.get('form') ?? '');
	const chosen = $derived(forms?.find((f) => f.id === chosenId) ?? null);
	const step = $derived(forms === null ? 'loading' : !forms.length || chosenId === 'other' || chosen ? 'form' : 'catalog');
	const pick = (id: string) => goto(`/portal/tickets/new${qs({ form: id })}`, { reset: false });

	// --- the form ------------------------------------------------------------------------------
	let subject = $state('');
	let description = $state('');
	let urgency = $state<Urgency>('normal');
	let files = $state<File[]>([]);
	let answers = $state<Record<string, string>>({});
	let questionFiles = $state<Record<string, File[]>>({});
	let busy = $state(false);
	let error = $state('');

	// A different card: start its answers afresh.
	$effect(() => {
		void chosenId;
		answers = {};
		questionFiles = {};
		error = '';
	});

	async function submit(e: SubmitEvent) {
		e.preventDefault();
		if (!chosen && !subject.trim()) {
			error = 'Give the request a subject.';
			return;
		}
		const missing = chosen?.questions.find((q) => q.required && (q.kind === 'file' ? !questionFiles[q.id]?.length : q.kind === 'checkbox' ? answers[q.id] !== 'true' : !answers[q.id]?.trim()));
		if (missing) {
			error = `${missing.label}: ${missing.kind === 'file' ? 'attach a file' : missing.kind === 'checkbox' ? 'this has to be ticked' : 'answer this question'}.`;
			return;
		}
		busy = true;
		error = '';
		try {
			const fields: Record<string, string> = { subject: subject.trim(), description, urgency };
			if (chosen) {
				fields.form_id = chosen.id;
				for (const q of chosen.questions) if (q.kind !== 'file' && answers[q.id] !== undefined) fields[`q:${q.id}`] = answers[q.id];
			}
			const body = formWith(fields, files);
			if (chosen) for (const q of chosen.questions) for (const f of questionFiles[q.id] ?? []) body.append(`file:${q.id}`, f, f.name);
			const r = await portal.form<{ id: string; number: number }>('/tickets', body);
			toast.success(`Request ${ticketNumber(r.number)} sent. We'll be in touch.`);
			await goto(`/portal/tickets/${r.id}`, { replace: true });
		} catch (e) {
			const m = e instanceof Error ? e.message : String(e);
			error = m.charAt(0).toUpperCase() + m.slice(1);
		} finally {
			busy = false;
		}
	}

	// --- articles that might already answer it --------------------------------------------------
	let suggestions = $state<KbSummary[]>([]);
	let suggestSeq = 0;
	let suggestTimer: ReturnType<typeof setTimeout> | undefined;
	$effect(() => {
		const text = `${chosen?.name ?? ''} ${subject} ${description}`.trim();
		clearTimeout(suggestTimer);
		if (text.length < 4) {
			suggestions = [];
			return;
		}
		const n = ++suggestSeq;
		suggestTimer = setTimeout(async () => {
			try {
				const rows = await portal.get<KbSummary[]>(`/kb/suggest${qs({ q: text.slice(0, 2000) })}`);
				if (n === suggestSeq) suggestions = rows;
			} catch {
				// Suggestions are a nicety: say nothing when they fail.
			}
		}, 500);
		return () => clearTimeout(suggestTimer);
	});
	function opened(a: KbSummary) {
		portal.post(`/kb/${a.id}/opened`).catch(() => {});
	}
</script>

<svelte:head><title>New request · Support portal</title></svelte:head>

<div class="mx-auto max-w-4xl space-y-6">
	<div>
		<a href={step === 'form' && forms?.length ? '/portal/tickets/new' : '/portal'} class="text-muted hover:text-fg inline-flex items-center gap-1 text-sm">
			<ArrowLeft class="size-4" aria-hidden="true" />{step === 'form' && forms?.length ? 'All request types' : 'All requests'}
		</a>
		<h1 class="mt-2 text-2xl font-medium">{chosen ? chosen.name : 'New request'}</h1>
		<p class="text-muted mt-1 text-sm">
			{#if step === 'catalog'}What do you need? Pick the closest match.{:else if chosen?.description}{chosen.description}{:else}Tell us what's going on. The more detail, the faster we can help.{/if}
		</p>
	</div>

	{#if loadError}
		<div class="card"><ErrorState error={loadError} onretry={loadCatalog} /></div>
	{:else if step === 'loading'}
		<div class="grid gap-3 sm:grid-cols-2">{#each Array(4) as _, i (i)}<div class="card p-4"><Skeleton lines={2} /></div>{/each}</div>
	{:else if step === 'catalog'}
		<ul class="grid gap-3 sm:grid-cols-2" aria-label="Request types">
			{#each forms ?? [] as f (f.id)}
				{@const Icon = requestIcon(f.icon)}
				<li>
					<button
						type="button"
						class="card hover:border-accent/50 hover:bg-hover/40 focus-visible:ring-accent/40 flex h-full w-full items-start gap-3 p-4 text-left transition-colors focus-visible:ring-2 focus-visible:outline-none"
						onclick={() => pick(f.id)}
					>
						<span class="bg-accent-soft text-accent inline-flex size-9 shrink-0 items-center justify-center rounded-md"><Icon class="size-5" /></span>
						<span class="min-w-0 flex-1">
							<span class="block font-medium">{f.name}</span>
							{#if f.description}<span class="text-muted mt-0.5 line-clamp-2 block text-sm">{f.description}</span>{/if}
						</span>
						<ChevronRight class="text-muted mt-2 size-4 shrink-0" aria-hidden="true" />
					</button>
				</li>
			{/each}
			<li>
				<button
					type="button"
					class="card border-dashed hover:bg-hover/40 focus-visible:ring-accent/40 flex h-full w-full items-start gap-3 p-4 text-left transition-colors focus-visible:ring-2 focus-visible:outline-none"
					onclick={() => pick('other')}
				>
					<span class="bg-sunken text-muted inline-flex size-9 shrink-0 items-center justify-center rounded-md"><MessageSquareText class="size-5" /></span>
					<span class="min-w-0 flex-1">
						<span class="block font-medium">Something else</span>
						<span class="text-muted mt-0.5 block text-sm">Describe it in your own words.</span>
					</span>
					<ChevronRight class="text-muted mt-2 size-4 shrink-0" aria-hidden="true" />
				</button>
			</li>
		</ul>
	{:else}
		<div class="grid grid-cols-[minmax(0,1fr)] items-start gap-6 lg:grid-cols-[minmax(0,1fr)_16rem]">
			<form class="card space-y-5 p-4 sm:p-6" onsubmit={submit}>
				<Field label="Subject" id="subject" required={!chosen} hint={chosen ? `Leave it empty to use “${chosen.name}”.` : 'A short summary, like “Printer on the 2nd floor won\'t print”.'}>
					<Input id="subject" required={!chosen} maxlength={300} bind:value={subject} class="h-10" placeholder={chosen?.name ?? ''} />
				</Field>
				{#each chosen?.questions ?? [] as q (q.id)}
					<div>
						{#if q.kind === 'checkbox'}
							<AnswerInput id="q-{q.id}" kind="checkbox" label={q.label} bind:value={answers[q.id]} disabled={busy} />
							{#if q.help}<p class="hint">{q.help}</p>{/if}
						{:else if q.kind === 'file'}
							<span class="label" id="q-{q.id}-label">{q.label}{#if q.required}<span class="text-danger" aria-hidden="true"> *</span>{/if}</span>
							{#if q.help}<p class="hint mt-0 mb-2">{q.help}</p>{/if}
							<FilePicker id="q-{q.id}" bind:files={() => questionFiles[q.id] ?? [], (v) => (questionFiles[q.id] = v)} disabled={busy} />
						{:else}
							<Field label={q.label} id="q-{q.id}" required={q.required} hint={q.help || undefined}>
								<AnswerInput id="q-{q.id}" kind={q.kind} options={q.options} label={q.label} required={q.required} bind:value={answers[q.id]} disabled={busy} />
							</Field>
						{/if}
					</div>
				{/each}
				<Field label={chosen ? 'Anything else we should know?' : 'Description'} id="description" hint={chosen ? undefined : 'What happened, when it started, and anything you\'ve already tried.'}>
					<Textarea id="description" rows={chosen ? 4 : 8} maxlength={100000} bind:value={description} />
				</Field>
				<Field label="How urgent is it?" id="urgency">
					<Select id="urgency" bind:value={urgency} options={urgencies} class="h-10 sm:max-w-xs" />
				</Field>
				<div>
					<span class="label" id="files-label">Attachments</span>
					<p class="hint mt-0 mb-2">Screenshots or documents that help explain it.</p>
					<FilePicker id="new-files" bind:files disabled={busy} />
				</div>
				{#if error}<p class="bg-danger-soft text-danger rounded-md px-3 py-2 text-sm" role="alert">{error}</p>{/if}
				<div class="border-border flex flex-wrap items-center justify-end gap-2 border-t pt-4">
					<Button variant="ghost" href="/portal">Cancel</Button>
					<Button variant="primary" type="submit" icon={Send} loading={busy}>Send request</Button>
				</div>
			</form>

			<aside aria-labelledby="kb-h" aria-live="polite" class={cx('card p-4', !suggestions.length && 'hidden lg:block')}>
				<h2 id="kb-h" class="flex items-center gap-2 text-sm font-semibold"><BookOpen class="text-muted size-4" aria-hidden="true" />Might help</h2>
				{#if suggestions.length}
					<p class="text-muted mt-1 text-xs">Articles that may already answer this.</p>
					<ul class="mt-3 space-y-3">
						{#each suggestions as a (a.id)}
							<li>
								<a href="/portal/kb/{a.id}" target="_blank" rel="noopener" class="group block text-sm" onclick={() => opened(a)}>
									<span class="text-accent font-medium group-hover:underline">{a.title}<ExternalLink class="ml-1 inline size-3 align-baseline" aria-hidden="true" /><span class="sr-only"> (opens in a new tab)</span></span>
									{#if a.category}<span class="text-muted block text-xs">{a.category}</span>{/if}
								</a>
							</li>
						{/each}
					</ul>
				{:else}
					<p class="text-muted mt-1 text-xs">As you type, articles from our knowledge base that may help show here.</p>
				{/if}
			</aside>
		</div>
	{/if}
</div>
