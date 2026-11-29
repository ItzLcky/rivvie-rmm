<script lang="ts">
	import { Paperclip } from '@lucide/svelte';
	import { bytes } from '#lib/format.js';
	import { attachmentHref as href } from '#lib/servicedesk/tickets.svelte.js';
	import type { TicketDetail } from '#lib/types.js';

	/** Every file on the ticket. Nothing when there are none. */
	let { t }: { t: TicketDetail } = $props();
</script>

{#if t.attachments.length}
	<section class="card" aria-labelledby="files-h">
		<header class="border-border min-h-12 border-b px-4 py-3"><h2 id="files-h" class="panel-title">Attachments</h2></header>
		<ul class="divide-border divide-y">
			{#each t.attachments as a (a.id)}
				<li class="flex items-center gap-2 px-4 py-2 text-sm">
					<Paperclip class="text-muted size-3.5 shrink-0" />
					<a class="link min-w-0 flex-1 truncate" href={href(t.id, a)}>{a.name}</a>
					<span class="text-muted shrink-0 text-xs">{bytes(a.size)}</span>
				</li>
			{/each}
		</ul>
	</section>
{/if}
