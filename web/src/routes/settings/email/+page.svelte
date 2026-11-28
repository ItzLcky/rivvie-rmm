<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import Tabs from '#lib/ui/Tabs.svelte';
	import BlockedSenders from './BlockedSenders.svelte';
	import EmailOptions from './EmailOptions.svelte';
	import StatusEmails from './StatusEmails.svelte';
	import Templates from './Templates.svelte';

	/** Service desk email: what the mail says, when it goes out, signatures, and who can't write in. */
	const tabs = [
		{ value: 'templates', label: 'Templates' },
		{ value: 'status', label: 'Status emails' },
		{ value: 'options', label: 'Signature and options' },
		{ value: 'blocked', label: 'Blocked senders' }
	];
	const tab = $derived(tabs.some((x) => x.value === page.url.searchParams.get('tab')) ? page.url.searchParams.get('tab')! : 'templates');
</script>

<svelte:head><title>Email · Company settings</title></svelte:head>

<Tabs label="Email settings" class="mb-4" value={tab} onchange={(v) => goto(`?tab=${v}`, { replace: true })} items={tabs} />
{#if tab === 'templates'}
	<Templates />
{:else if tab === 'status'}
	<StatusEmails />
{:else if tab === 'options'}
	<EmailOptions />
{:else}
	<BlockedSenders />
{/if}
