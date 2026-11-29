<script lang="ts">
	import { cascadeState, settleCascade } from '#lib/servicedesk/core.svelte.js';
	import { plural } from '#lib/format.js';
	import Button from '#lib/ui/Button.svelte';
	import Modal from '#lib/ui/Modal.svelte';

	/** Asked when a parent ticket with open children is resolved or closed. Mount once on the page. */
</script>

{#if cascadeState.current}
	{@const c = cascadeState.current}
	<Modal title="Move the child tickets too?" description="This ticket has {plural(c.count, 'open child ticket')}. They can move to {c.status} with it and take its resolution." onclose={() => settleCascade(null)} size="sm">
		<p class="text-muted text-sm">Children that already have a resolution keep their own.</p>
		{#snippet footer()}
			<Button onclick={() => settleCascade(null)}>Cancel</Button>
			<Button onclick={() => settleCascade(false)}>Only this ticket</Button>
			<Button variant="primary" onclick={() => settleCascade(true)}>Include children</Button>
		{/snippet}
	</Modal>
{/if}
