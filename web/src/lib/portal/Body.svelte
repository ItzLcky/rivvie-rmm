<script lang="ts">
	import { cx } from '#lib/format.js';
	import { renderTicketMd } from '#lib/servicedesk/markdown.js';
	import '#lib/docs/doc.css';
	import '#lib/servicedesk/ticket-md.css';

	/**
	 * A conversation entry's text in the portal: Markdown (sanitised, with the app's renderer and
	 * the portal's links to attachments) when it was written as Markdown, else plain text.
	 */
	let { body, format, ticketId, class: klass = '' }: { body: string; format?: string | null; ticketId: string; class?: string } = $props();
	const html = $derived(format === 'md' && body ? renderTicketMd(body, { ticketId, portal: true }) : '');
</script>

{#if html}
	<div class={cx('doc-prose ticket-md break-words', klass)}>{@html html}</div>
{:else}
	<div class={cx('break-words whitespace-pre-wrap', klass)}>{body}</div>
{/if}
