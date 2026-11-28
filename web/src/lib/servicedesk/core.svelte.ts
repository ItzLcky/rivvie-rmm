/** Ticketing core helpers: the category tree, snooze presets, the cascade prompt's state. */
import type { TicketCategory } from './types.js';

/** Categories usable on a board: not archived, and the category and its parents allow the board. */
export function categoriesFor(all: TicketCategory[], boardId: string, keep?: string | null): TicketCategory[] {
	const byId = new Map(all.map((c) => [c.id, c]));
	const ok = (c: TicketCategory): boolean => {
		if (c.id === keep) return true;
		if (c.archived || (c.board_ids.length && !c.board_ids.includes(boardId))) return false;
		const p = c.parent_id ? byId.get(c.parent_id) : null;
		return p ? ok(p) : true;
	};
	return all.filter(ok);
}

/** The ids from the top-level category down to `id`. */
export function categoryPath(all: TicketCategory[], id: string | null): string[] {
	const byId = new Map(all.map((c) => [c.id, c]));
	const out: string[] = [];
	let c = id ? byId.get(id) : undefined;
	while (c && out.length < 3) {
		out.unshift(c.id);
		c = c.parent_id ? byId.get(c.parent_id) : undefined;
	}
	return out;
}

/** "Hardware › Printer › Toner". */
export function categoryLabel(all: TicketCategory[], id: string | null): string {
	const byId = new Map(all.map((c) => [c.id, c]));
	return categoryPath(all, id).map((x) => byId.get(x)!.name).join(' › ');
}

/** Snooze presets, from `now`: later today (+3 h), tomorrow at 9, next Monday at 9. */
export function snoozePresets(now = new Date()): { value: string; label: string; at: Date }[] {
	const at9 = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate(), 9, 0, 0);
	const tomorrow = at9(new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1));
	const days = (8 - now.getDay()) % 7 || 7;
	const monday = at9(new Date(now.getFullYear(), now.getMonth(), now.getDate() + days));
	return [
		{ value: 'later', label: 'Later today', at: new Date(now.getTime() + 3 * 3600_000) },
		{ value: 'tomorrow', label: 'Tomorrow', at: tomorrow },
		{ value: 'week', label: 'Next week', at: monday }
	];
}

/** An ISO time as the value of a `datetime-local` input (local time, minutes). */
export function toLocalInput(iso: string | null): string {
	if (!iso) return '';
	const d = new Date(iso);
	const p = (n: number) => String(n).padStart(2, '0');
	return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** A `datetime-local` value as ISO, or null when empty. */
export function fromLocalInput(v: string): string | null {
	return v ? new Date(v).toISOString() : null;
}

/** 90 → "1 h 30 min". */
export function hm(mins: number): string {
	const h = Math.floor(mins / 60);
	const m = Math.round(mins % 60);
	return h && m ? `${h} h ${m} min` : h ? `${h} h` : `${m} min`;
}

/** The cascade prompt: resolving or closing a parent with open children asks whether they follow. */
export const cascadeState = $state<{ current: { count: number; status: string; resolve: (v: boolean | null) => void } | null }>({ current: null });

/** true: the children follow; false: only this ticket; null: cancelled. */
export function askCascade(count: number, status: string): Promise<boolean | null> {
	cascadeState.current?.resolve(null);
	return new Promise((resolve) => {
		cascadeState.current = { count, status, resolve };
	});
}

export function settleCascade(v: boolean | null) {
	const c = cascadeState.current;
	cascadeState.current = null;
	c?.resolve(v);
}
