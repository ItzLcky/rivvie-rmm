<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import Segmented from '#lib/ui/Segmented.svelte';

	// The Service desk settings' pages (T3 added rules, pools and transitions beside the setup; T5 the catalog).
	const pages = [
		{ value: '/settings/service-desk', label: 'Setup' },
		{ value: '/settings/service-desk/rules', label: 'Rules' },
		{ value: '/settings/service-desk/pools', label: 'Assignment' },
		{ value: '/settings/service-desk/transitions', label: 'Transitions' },
		// T5: the portal's request catalog.
		{ value: '/settings/service-desk/catalog', label: 'Request catalog' }
	];
</script>

<div class="mb-5 max-w-full overflow-x-auto">
	<Segmented label="Service desk settings" value={page.url.pathname} options={pages} onchange={(v) => goto(v)} />
</div>
