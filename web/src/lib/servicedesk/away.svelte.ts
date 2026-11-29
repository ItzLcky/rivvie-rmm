import { api } from '#lib/api.js';

/** The signed-in technician's "away" mark (assignment pools skip them until then). */
export const away = $state<{ until: string | null; loaded: boolean }>({ until: null, loaded: false });

export async function loadAway() {
	try {
		away.until = (await api.get<{ away_until: string | null }>('/account/away')).away_until;
	} catch {
		away.until = null;
	}
	away.loaded = true;
}

/** Away until 08:00 tomorrow (local time), or back now. */
export async function toggleAway() {
	if (away.until) {
		await api.put('/account/away', { away_until: null });
		away.until = null;
		return;
	}
	const t = new Date();
	t.setDate(t.getDate() + 1);
	t.setHours(8, 0, 0, 0);
	away.until = (await api.put<{ away_until: string | null }>('/account/away', { away_until: t.toISOString() })).away_until;
}
