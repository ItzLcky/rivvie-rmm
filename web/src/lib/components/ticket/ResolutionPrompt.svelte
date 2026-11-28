<script lang="ts">
	import { ticketNumber } from '#lib/servicedesk/tickets.svelte.js';
	import { resolutionAsk } from '#lib/servicedesk/views.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Field from '#lib/ui/Field.svelte';
	import Modal from '#lib/ui/Modal.svelte';

	/** Asks for the resolution a status needs, for moves made from the list or the board. */
	let text = $state('');
	const t = $derived(resolutionAsk.ticket);
	function done(v: string | null) {
		resolutionAsk.resolve(v);
		text = '';
	}
</script>

{#if t}
	<Modal title="Resolution for {ticketNumber(t.number)}" description="This status needs a resolution: what fixed it? The client sees it." onclose={() => done(null)} size="md">
		<form id="resolution-ask" onsubmit={(e) => (e.preventDefault(), text.trim() && done(text.trim()))}>
			<Field label="Resolution" id="resolution-text"><textarea id="resolution-text" class="control w-full" rows="5" bind:value={text}></textarea></Field>
		</form>
		{#snippet footer()}
			<Button variant="ghost" onclick={() => done(null)}>Cancel</Button>
			<Button variant="primary" type="submit" form="resolution-ask" disabled={!text.trim()}>Save and move</Button>
		{/snippet}
	</Modal>
{/if}
