import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mockApi } from './mock';

// Workflow and automation (docs/design/ticketing-revamp.md, T3): the Service desk settings'
// rules, pools and transitions, recurring tickets and the one-click approval page.

const pages: [string, string][] = [
	['settings-rules', '/settings/service-desk/rules'],
	['settings-pools', '/settings/service-desk/pools'],
	['settings-transitions', '/settings/service-desk/transitions'],
	['tickets-recurring', '/tickets/recurring'],
	['approve', '/approve/tok-ok']
];

async function settle(page: Page) {
	await page.locator('h1').first().waitFor({ timeout: 30_000 });
	await expect(page.locator('[aria-busy="true"]')).toHaveCount(0, { timeout: 20_000 });
	await page.evaluate(() => document.fonts.ready);
	await page.waitForTimeout(250);
}

async function axe(page: Page) {
	const r = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa']).analyze();
	const problems = r.violations
		.filter((v) => v.impact === 'serious' || v.impact === 'critical')
		.map((v) => `${v.id} (${v.impact}): ${v.nodes.slice(0, 3).map((n) => n.target.join(' ')).join(' | ')}`);
	expect(problems, problems.join('\n')).toEqual([]);
}

for (const theme of ['light', 'dark'] as const) {
	test.describe(`${theme} ticket rules`, () => {
		test.use({ colorScheme: theme });

		for (const [name, path] of pages) {
			test(name, async ({ page }) => {
				await mockApi(page);
				await page.goto(path);
				await settle(page);
				await expect(page).toHaveScreenshot(`${theme}-${name}.png`, { fullPage: true });
				await axe(page);
			});
		}

		test('rule editor', async ({ page }) => {
			await mockApi(page);
			await page.goto('/settings/service-desk/rules');
			await settle(page);
			await page.getByRole('button', { name: 'Edit Backup failure alerts to the Alerts board' }).click();
			const dialog = page.getByRole('dialog', { name: 'Edit Backup failure alerts to the Alerts board' });
			await expect(dialog.getByRole('textbox', { name: 'Name' })).toHaveValue('Backup failure alerts to the Alerts board');
			await expect(dialog.getByRole('combobox', { name: 'Board', exact: true })).toHaveValue('b-alerts');
			// Keyboard: a condition can be added and its field changed without the mouse.
			await dialog.getByRole('button', { name: 'Condition', exact: true }).focus();
			await page.keyboard.press('Enter');
			await expect(dialog.getByRole('combobox', { name: 'Field' })).toHaveCount(3);
			await settle(page);
			await expect(page).toHaveScreenshot(`${theme}-rule-editor.png`);
			await axe(page);
		});

		test('rule runs', async ({ page }) => {
			await mockApi(page);
			await page.goto('/settings/service-desk/rules');
			await settle(page);
			await page.getByRole('button', { name: 'What Backup failure alerts to the Alerts board did' }).click();
			const dialog = page.getByRole('dialog', { name: /What Backup failure alerts/ });
			await expect(dialog.getByText("that category isn't used on the ticket's board")).toBeVisible();
			await expect(page).toHaveScreenshot(`${theme}-rule-runs.png`);
		});

		test('recurring ticket form', async ({ page }) => {
			await mockApi(page);
			await page.goto('/tickets/recurring');
			await settle(page);
			await page.getByRole('button', { name: 'Edit Monthly patch review' }).click();
			const dialog = page.getByRole('dialog', { name: 'Edit Monthly patch review' });
			await expect(dialog.getByRole('combobox', { name: 'How often' })).toHaveValue('0 9 1 * *');
			await expect(dialog.getByText(/^Next:/)).toBeVisible();
			await settle(page);
			await expect(page).toHaveScreenshot(`${theme}-recurring-form.png`);
			await axe(page);
		});

		test.describe('phone', () => {
			test.use({ viewport: { width: 375, height: 812 }, isMobile: true, hasTouch: true });
			test('rules', async ({ page }) => {
				await mockApi(page);
				await page.goto('/settings/service-desk/rules');
				await settle(page);
				await expect(page).toHaveScreenshot(`${theme}-phone-settings-rules.png`, { fullPage: true });
			});
			test('rule editor', async ({ page }) => {
				await mockApi(page);
				await page.goto('/settings/service-desk/rules');
				await settle(page);
				await page.getByRole('button', { name: 'Edit P1 unassigned for 15 minutes' }).click();
				await expect(page.getByRole('dialog', { name: 'Edit P1 unassigned for 15 minutes' }).getByRole('combobox', { name: 'Clock' })).toHaveValue('unassigned');
				await settle(page);
				await expect(page).toHaveScreenshot(`${theme}-phone-rule-editor.png`);
				const overflow = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
				expect(overflow, 'no sideways scrolling at phone width').toBe(false);
			});
		});
	});
}
