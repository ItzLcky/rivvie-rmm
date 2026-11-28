<script lang="ts">
	import { api } from '#lib/api.js';
	import { resource } from '#lib/resource.svelte.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { EmailOptions } from '#lib/types.js';
	import Async from '#lib/ui/Async.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Switch from '#lib/ui/Switch.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	/** The company signature, and how replies and incoming mail are handled. */
	const res = resource(() => api.get<{ options: EmailOptions }>('/settings/email').then((s) => s.options));
	let form = $state<EmailOptions | null>(null);
	$effect(() => {
		if (res.data) form = { ...res.data };
	});
	let saving = $state(false);
	async function save(e: SubmitEvent) {
		e.preventDefault();
		saving = true;
		if (await attempt(() => api.put('/settings/email/options', form), 'Email options saved.')) res.reload();
		saving = false;
	}
</script>

<Async {res}>
	{#snippet children()}
		{#if form}
			<form class="card max-w-2xl space-y-4 p-5" onsubmit={save} aria-labelledby="eo-h">
				<h2 id="eo-h" class="font-semibold">Signature and options</h2>
				<Field label="Company signature" id="eo-sig" hint="Markdown. Used under replies from technicians who haven't set their own (in the reply box). {'{{technician.name}}'} and {'{{company.name}}'} work here.">
					<Textarea id="eo-sig" rows={4} bind:value={form.email_signature} maxlength={2000} placeholder={'{{technician.name}}\n{{company.name}} service desk'} />
				</Field>
				<Switch bind:checked={form.email_history}>Quote the conversation so far under each reply</Switch>
				<Switch bind:checked={form.email_trim_signatures}>Leave out signatures and disclaimers from incoming mail</Switch>
				<div class="flex justify-end"><Button variant="primary" type="submit" loading={saving}>Save</Button></div>
			</form>
		{/if}
	{/snippet}
</Async>
