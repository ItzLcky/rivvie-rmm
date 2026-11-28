<script lang="ts">
	import Badge from '#lib/ui/Badge.svelte';
	import { statusLabel, statusTone } from './format';

	/** The status as the client sees it: the board's portal label when it has one, else the category's wording. */
	let { category, label }: { category: string; label?: string | null } = $props();
</script>

<Badge tone={statusTone(category)} dot>{label?.trim() || statusLabel(category)}</Badge>
