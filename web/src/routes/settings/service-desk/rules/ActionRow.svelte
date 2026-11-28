<script lang="ts">
	import { ArrowDown, ArrowUp, Trash2 } from '@lucide/svelte';
	import { actionLabel } from '#lib/servicedesk/rules.js';
	import type { RuleAction } from '#lib/types.js';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Field from '#lib/ui/Field.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Input from '#lib/ui/Input.svelte';
	import Select from '#lib/ui/Select.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import type { Lookups } from './lookups.js';
	import PickMany from './PickMany.svelte';

	/** One action of a rule, with the fields its type needs. */
	let { action = $bindable(), lk, idp, first, last, onmove, onremove }: {
		action: RuleAction; lk: Lookups; idp: string; first: boolean; last: boolean; onmove: (by: number) => void; onremove: () => void;
	} = $props();

	const none = (label: string) => [{ value: '', label }];
	const pick = (list: { value: string; label: string; hint?: string }[], placeholder = 'Choose…') => [{ value: '', label: placeholder, disabled: true }, ...list.map((i) => ({ value: i.value, label: i.hint ? `${i.hint} › ${i.label}` : i.label }))];
	const priorityChoice = $derived(action.step ? `step:${action.step}` : String(action.priority ?? 2));
	function setPriority(v: string) {
		if (v.startsWith('step:')) {
			action.step = Number(v.slice(5));
			delete action.priority;
		} else {
			action.priority = Number(v);
			delete action.step;
		}
	}
	const vars = '{{ticket.number}}, {{ticket.subject}}, {{ticket.url}}, {{ticket.status}}, {{ticket.priority}}, {{client.name}}, {{contact.name}}, {{technician.name}}, {{company.name}}';
</script>

<div class="border-border space-y-2 rounded-md border p-3">
	<div class="flex items-center gap-2">
		<span class="text-sm font-medium">{actionLabel(action.type)}</span>
		<span class="ml-auto flex gap-1">
			<IconButton icon={ArrowUp} size="sm" label="Move up" disabled={first} onclick={() => onmove(-1)} />
			<IconButton icon={ArrowDown} size="sm" label="Move down" disabled={last} onclick={() => onmove(1)} />
			<IconButton icon={Trash2} size="sm" variant="danger-ghost" label="Remove action" onclick={onremove} />
		</span>
	</div>
	{#if action.type === 'set_status'}
		<Select aria-label="Status" bind:value={() => action.status_id ?? '', (v) => (action.status_id = v)} options={pick(lk.statuses)} />
	{:else if action.type === 'set_priority'}
		<Select
			aria-label="Priority"
			bind:value={() => priorityChoice, setPriority}
			options={[...lk.priorities, { value: 'step:-1', label: 'One level higher' }, { value: 'step:1', label: 'One level lower' }]}
		/>
	{:else if action.type === 'set_owner'}
		<Select aria-label="Owner" bind:value={() => action.user_id ?? '', (v) => (action.user_id = v || null)} options={[...none('Nobody (unassign)'), ...lk.users]} />
	{:else if action.type === 'assign_pool'}
		<Select aria-label="Pool" bind:value={() => action.pool_id ?? '', (v) => (action.pool_id = v)} options={pick(lk.pools, lk.pools.length ? 'Choose a pool…' : 'No pools yet')} />
	{:else if action.type === 'set_team'}
		<Select aria-label="Team" bind:value={() => action.team_id ?? '', (v) => (action.team_id = v || null)} options={[...none('No team'), ...lk.teams]} />
	{:else if action.type === 'set_board'}
		<Select aria-label="Board" bind:value={() => action.board_id ?? '', (v) => (action.board_id = v)} options={pick(lk.boards)} />
	{:else if action.type === 'set_type'}
		<Select aria-label="Type" bind:value={() => action.type_id ?? '', (v) => (action.type_id = v || null)} options={[...none('No type'), ...lk.types]} />
	{:else if action.type === 'set_category'}
		<Select aria-label="Category" bind:value={() => action.category_id ?? '', (v) => (action.category_id = v || null)} options={[...none('No category'), ...lk.categories]} />
	{:else if action.type === 'set_due'}
		<div class="flex flex-wrap items-center gap-3">
			<label class="flex items-center gap-2 text-sm">In <Input class="w-24" type="number" min={0} max={8760} aria-label="Hours" bind:value={() => action.hours ?? 24, (v) => (action.hours = Number(v))} /> hours</label>
			<Checkbox checked={!!action.business} onchange={(on: boolean) => (action.business = on)}>Business hours</Checkbox>
		</div>
	{:else if action.type === 'add_tags'}
		<PickMany id="{idp}-tags" label="Tags" items={lk.tags} bind:value={() => action.tag_ids ?? [], (v) => (action.tag_ids = v)} />
	{:else if action.type === 'add_resources' || action.type === 'add_followers'}
		<PickMany id="{idp}-users" label="Technicians" items={lk.users} bind:value={() => action.user_ids ?? [], (v) => (action.user_ids = v)} />
	{:else if action.type === 'set_field'}
		<div class="grid gap-2 sm:grid-cols-2">
			<Input aria-label="Custom field name" placeholder="field_name" bind:value={() => action.name ?? '', (v) => (action.name = v)} />
			<Input aria-label="Value" placeholder="Value" bind:value={() => String(action.value ?? ''), (v) => (action.value = v)} />
		</div>
	{:else if action.type === 'add_note'}
		<Textarea aria-label="Note" rows={3} maxlength={10000} bind:value={() => action.body ?? '', (v) => (action.body = v)} />
	{:else if action.type === 'send_mail'}
		<div class="space-y-2">
			<div class="grid gap-2 sm:grid-cols-2">
				<Select
					aria-label="Send to"
					bind:value={() => action.to ?? 'owner', (v) => (action.to = v)}
					options={[{ value: 'owner', label: 'The owner' }, { value: 'team', label: "The ticket's team" }, { value: 'contact', label: 'The contact' }, { value: 'address', label: 'An address' }]}
				/>
				{#if action.to === 'address'}<Input type="email" aria-label="Address" placeholder="name@example.com" bind:value={() => action.address ?? '', (v) => (action.address = v)} />{/if}
			</div>
			<Field label="Email" id="{idp}-template" hint="A template from Settings › Email, or a message of your own.">
				<Select id="{idp}-template" bind:value={() => action.template ?? '', (v) => (action.template = v)} options={[{ value: '', label: 'Write the message here' }, ...lk.emailTemplates.map((t) => ({ value: t.value, label: t.hint ? `${t.label} (${t.hint.toLowerCase()})` : t.label }))]} />
			</Field>
			{#if !action.template}
				<Field label="Subject" id="{idp}-subject"><Input id="{idp}-subject" maxlength={300} bind:value={() => action.subject ?? '', (v) => (action.subject = v)} /></Field>
				<Field label="Message" id="{idp}-body" hint="Markdown. Placeholders: {vars}.">
					<Textarea id="{idp}-body" rows={4} maxlength={20000} bind:value={() => action.body ?? '', (v) => (action.body = v)} />
				</Field>
			{/if}
		</div>
	{:else if action.type === 'notify_channel'}
		<div class="grid gap-2 sm:grid-cols-2">
			<Select aria-label="Channel" bind:value={() => action.channel_id ?? '', (v) => (action.channel_id = v)} options={pick(lk.channels)} />
			<Input aria-label="Message" placeholder="Message (default: the rule and ticket)" maxlength={500} bind:value={() => action.message ?? '', (v) => (action.message = v)} />
		</div>
	{:else if action.type === 'page_oncall'}
		<Select aria-label="Escalation policy" bind:value={() => action.policy_id ?? '', (v) => (action.policy_id = v)} options={pick(lk.policies)} />
	{:else if action.type === 'apply_template'}
		<Select aria-label="Template" bind:value={() => action.template_id ?? '', (v) => (action.template_id = v)} options={pick(lk.templates)} />
	{:else if action.type === 'create_child'}
		<div class="space-y-2">
			<Input aria-label="Subject" placeholder="Subject, e.g. Order a replacement for {'{{ticket.number}}'}" maxlength={300} bind:value={() => action.subject ?? '', (v) => (action.subject = v)} />
			<Textarea aria-label="Description" rows={2} bind:value={() => action.body ?? '', (v) => (action.body = v)} />
		</div>
	{:else if action.type === 'webhook'}
		<Select aria-label="Webhook" bind:value={() => action.subscription_id ?? '', (v) => (action.subscription_id = v)} options={pick(lk.webhooks, lk.webhooks.length ? 'Choose a webhook…' : 'No webhooks yet')} />
	{:else if action.type === 'link_agents'}
		<p class="text-muted text-xs">Links the client's devices whose name appears in the subject.</p>
	{:else if action.type === 'triage'}
		<p class="text-muted text-xs">A new ticket from this mail is filed without a client, for someone to sort out.</p>
	{:else if action.type === 'drop'}
		<p class="text-muted text-xs">The mail is logged as ignored and no ticket is opened or updated.</p>
	{/if}
</div>
