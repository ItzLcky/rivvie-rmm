<script lang="ts">
	import type { FieldKind } from '#lib/types.js';
	import Input from '#lib/ui/Input.svelte';
	import Select from '#lib/ui/Select.svelte';

	type Value = string | number | boolean | null;
	/**
	 * One custom field's control, by kind. `onchange` fires once per committed edit (a choice, a
	 * date, or leaving a text box), with null for an emptied field.
	 */
	let {
		id,
		kind,
		options = [],
		value,
		required = false,
		disabled = false,
		onchange
	}: { id: string; kind: FieldKind; options?: string[]; value: Value; required?: boolean; disabled?: boolean; onchange: (v: Value) => void } = $props();

	let text = $state('');
	$effect(() => {
		text = value === null || value === undefined ? '' : String(value);
	});
	function commit() {
		const t = text.trim();
		const v: Value = t === '' ? null : kind === 'number' ? Number(t) : t;
		if (v !== value && !(kind === 'number' && Number.isNaN(v))) onchange(v);
	}
</script>

{#if kind === 'bool'}
	<Select
		{id}
		class="w-full"
		{disabled}
		value={value === null ? '' : value ? 'yes' : 'no'}
		onchange={(e) => onchange(e.currentTarget.value === '' ? null : e.currentTarget.value === 'yes')}
		options={[{ value: '', label: '–' }, { value: 'yes', label: 'Yes' }, { value: 'no', label: 'No' }]}
	/>
{:else if kind === 'select'}
	<Select {id} class="w-full" {disabled} value={(value as string) ?? ''} onchange={(e) => onchange(e.currentTarget.value || null)} options={[{ value: '', label: '–' }, ...options.map((o) => ({ value: o, label: o }))]} />
{:else if kind === 'date'}
	<Input {id} type="date" {disabled} {required} value={(value as string) ?? ''} onchange={(e) => onchange(e.currentTarget.value || null)} />
{:else}
	<Input {id} type={kind === 'number' ? 'number' : 'text'} step={kind === 'number' ? 'any' : undefined} {disabled} {required} maxlength={kind === 'text' ? 2000 : undefined} bind:value={text} onchange={commit} autocomplete="off" />
{/if}
