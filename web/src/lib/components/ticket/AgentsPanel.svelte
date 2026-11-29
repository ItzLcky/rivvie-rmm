<script lang="ts">
	import { MonitorUp, Play, SquareTerminal, Unlink } from '@lucide/svelte';
	import { api } from '#lib/api.js';
	import { ago, pct } from '#lib/format.js';
	import { attempt } from '#lib/toast.svelte.js';
	import type { AgentSummary, TicketAgent, TicketDetail } from '#lib/types.js';
	import Badge from '#lib/ui/Badge.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Combobox from '#lib/ui/Combobox.svelte';
	import EmptyState from '#lib/ui/EmptyState.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import HealthBadge from '#lib/components/HealthBadge.svelte';
	import RunScript from '#lib/components/RunScript.svelte';
	import SeverityBadge from '#lib/components/SeverityBadge.svelte';
	import Status from '#lib/components/Status.svelte';
	import UsageBar from '#lib/components/UsageBar.svelte';

	/** The linked agents' live state with their RMM actions; link one of the client's agents. */
	let { t, tech, clientAgents, onchange }: { t: TicketDetail; tech: boolean; clientAgents: AgentSummary[]; onchange: () => unknown } = $props();

	let running = $state<TicketAgent | null>(null);
	async function linkAgent(agentId: string) {
		if (agentId && (await attempt(() => api.post(`/tickets/${t.id}/agents`, { agent_id: agentId })))) onchange();
	}
	async function unlinkAgent(a: TicketAgent) {
		if (await attempt(() => api.del(`/tickets/${t.id}/agents/${a.id}`), `${a.hostname} unlinked.`)) onchange();
	}
</script>

<section class="card" aria-labelledby="agents-h">
	<header class="border-border flex items-center justify-between min-h-12 border-b px-4 py-3">
		<h2 id="agents-h" class="panel-title">Agents</h2>
	</header>
	{#if t.agents.length}
		<ul class="divide-border divide-y">
			{#each t.agents as a (a.id)}
				{@const m = a.last_metrics}
				<li class="space-y-2 px-4 py-3">
					<div class="flex items-center gap-2">
						<a class="hover:text-accent min-w-0 flex-1 truncate font-medium" href="/agents/{a.id}">{a.hostname}</a>
						<Status online={a.online} />
					</div>
					<div class="text-muted flex flex-wrap items-center gap-2 text-xs">
						<HealthBadge health={a.health} agent={a} />
						<span>{a.site_name}</span>
						{#if !a.online}<span>seen {ago(a.last_seen_at)}</span>{/if}
						{#if a.missing_patches}<a class="link" href="/agents/{a.id}?tab=patches">{a.missing_patches} update{a.missing_patches === 1 ? '' : 's'} missing</a>{/if}
						{#if a.reboot_pending}<Badge tone="warning">Restart pending</Badge>{/if}
					</div>
					{#if m && a.online}
						<div class="grid grid-cols-[auto_1fr] items-center gap-x-3 gap-y-1 text-xs">
							<span class="text-muted">CPU</span><UsageBar value={m.cpu_percent} />
							<span class="text-muted">Memory</span><UsageBar value={pct(m.mem_used, m.mem_total)} />
							<span class="text-muted">Disk</span><UsageBar value={a.disk_max_pct} />
						</div>
					{/if}
					{#if a.alerts.length}
						<ul class="space-y-1">
							{#each a.alerts as al (al.id)}
								<li class="flex items-center gap-2 text-xs"><SeverityBadge severity={al.severity} /><a class="link min-w-0 flex-1 truncate" href="/alerts/{al.id}">{al.title}</a></li>
							{/each}
						</ul>
					{/if}
					{#if tech && !t.merged_into}
						<div class="flex flex-wrap gap-1.5">
							<Button size="xs" icon={Play} onclick={() => (running = a)}>Run script</Button>
							<Button size="xs" icon={SquareTerminal} disabled={!a.online} href={a.online ? `/agents/${a.id}?tab=terminal&ticket=${t.id}` : undefined}>Terminal</Button>
							{#if a.capabilities.includes('desktop')}<Button size="xs" icon={MonitorUp} disabled={!a.online} href={a.online ? `/agents/${a.id}?tab=desktop&ticket=${t.id}` : undefined}>Desktop</Button>{/if}
							<IconButton size="sm" icon={Unlink} label="Unlink {a.hostname}" onclick={() => unlinkAgent(a)} />
						</div>
					{/if}
				</li>
			{/each}
		</ul>
	{:else}
		<EmptyState compact title="No agents linked" description={t.client_id ? 'Link the machines this ticket is about to see their state here.' : 'Choose a client first.'} />
	{/if}
	{#if tech && t.client_id && !t.merged_into}
		<div class="border-border border-t px-4 py-3">
			{#key t.agents.length}
				<Combobox
					label="Link an agent"
					value=""
					placeholder="Link an agent…"
					items={clientAgents.filter((a) => !t.agents.some((x) => x.id === a.id)).map((a) => ({ value: a.id, label: a.hostname, hint: a.site_name }))}
					onchange={linkAgent}
				/>
			{/key}
		</div>
	{/if}
</section>

{#if running}<RunScript agents={[running]} ticketId={t.id} onclose={() => (running = null)} />{/if}
