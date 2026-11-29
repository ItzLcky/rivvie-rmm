<script lang="ts">
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';

	/**
	 * One answer in the portal, as text: a request form's question or a ticket field the client
	 * may edit. `bool` and `checkbox` read "true" / "false".
	 */
	let {
		id,
		kind,
		options = [],
		// No fallback: a form binds answers it hasn't been given yet (undefined).
		value = $bindable(),
		required = false,
		label,
		disabled = false
	}: { id: string; kind: string; options?: string[]; value?: string | undefined; required?: boolean; label: string; disabled?: boolean } = $props();

	let ticked = $state(value === 'true');
	$effect(() => {
		if (kind === 'checkbox' || kind === 'bool') value = ticked ? 'true' : 'false';
	});
</script>

{#if kind === 'long'}
	<Textarea {id} rows={4} maxlength={20000} bind:value {required} {disabled} />
{:else if kind === 'select'}
	<Select {id} value={value ?? ''} onchange={(e) => (value = e.currentTarget.value)} {required} {disabled} class="h-10 sm:max-w-sm" options={[{ value: '', label: required ? 'Choose…' : 'None' }, ...options.map((o) => ({ value: o, label: o }))]} />
{:else if kind === 'checkbox' || kind === 'bool'}
	<Checkbox {id} bind:checked={ticked} {disabled}>{label}</Checkbox>
{:else if kind === 'number'}
	<Input {id} type="number" step="any" inputmode="decimal" bind:value {required} {disabled} class="h-10 sm:max-w-xs" />
{:else if kind === 'date'}
	<Input {id} type="date" bind:value {required} {disabled} class="h-10 sm:max-w-xs" />
{:else}
	<Input {id} maxlength={2000} bind:value {required} {disabled} class="h-10" />
{/if}
