import { expect, test } from '@playwright/test';
import { attachErrorTracker } from './helpers/browser';
import { clearCache, createAnnouncedDrop, createStockedDrop, execSql, resetDatabase } from './helpers/db';

test.beforeEach(() => {
    resetDatabase();
});

test('updates what is left while the page is open, and trims a choice to match', async ({ page }) => {
    const errors = attachErrorTracker(page);
    const shop = createStockedDrop({ mince: 10 });
    const more = '[aria-label="One more 500g Beef Mince"]';

    await page.goto('/order');
    await expect(page.locator('body')).toContainText('10 left');
    await page.locator(more).click();
    await page.locator(more).click();
    await page.locator(more).click();

    execSql(`UPDATE drop_items SET available = 2 WHERE id = ${shop.minceId};`);
    clearCache();

    await expect(page.locator('body')).toContainText('2 left');
    await expect(page.locator('body')).toContainText(
        'There are only 2 of the 500g Beef Mince left, so we’ve changed your order to 2.',
    );
    errors.assertNoErrors();
});

test('takes an extra off the list when the last one goes while the page is open', async ({ page }) => {
    const errors = attachErrorTracker(page);
    const shop = createStockedDrop({ mince: 10 });
    const row = 'li:has([aria-label="One more 500g Beef Mince"])';

    await page.goto('/order');
    await expect(page.locator(row)).toBeVisible();

    execSql(`UPDATE drop_items SET available = 0 WHERE id = ${shop.minceId};`);
    clearCache();

    await expect(page.locator('body')).toContainText('The extras have sold out.');
    await expect(page.locator(row)).toBeHidden();
    errors.assertNoErrors();
});

test('counts down to a scheduled drop in the announcement bar', async ({ page }) => {
    const errors = attachErrorTracker(page);
    createStockedDrop({ opensAtOffsetSeconds: 2 * 86_400 + 1800 });

    await page.goto('/order');
    await expect(page.locator('body')).toContainText('· in 2d 0h');
    errors.assertNoErrors();
});

test('counts down to an announced date before the drop is published', async ({ page }) => {
    const errors = attachErrorTracker(page);
    createAnnouncedDrop(2 * 86_400 + 1800);

    await page.goto('/');
    await expect(page.locator('body')).toContainText('· opens in 2d 0h');
    errors.assertNoErrors();
});

test('opens the drop on time, without a reload', async ({ page }) => {
    const errors = attachErrorTracker(page);
    createStockedDrop({ opensAtOffsetSeconds: 3 });

    await page.goto('/order');
    await expect(page.locator('body')).toContainText('Orders open');
    await expect(page.locator('body')).toContainText('Orders are open. Stock updates live as people order.');
    await expect(page.getByRole('button', { name: 'Continue to payment' })).toBeEnabled();
    errors.assertNoErrors();
});

test('announces the next drop date, then goes back to coming soon once it has passed', async ({ page }) => {
    const errors = attachErrorTracker(page);
    const { announcedLabel } = createAnnouncedDrop(3);

    await page.goto('/');
    const announcedText = `Next drop: ${announcedLabel}`;
    await expect(page.locator('body')).toContainText(announcedText);
    await expect(page.locator('body')).toContainText('Next drop coming soon', { timeout: 10_000 });
    for (const el of await page.locator('[data-drop-show="announced"]').all()) {
        await expect(el).toBeHidden();
    }
    errors.assertNoErrors();
});

test('drops the announced date from the sold-out message once it has passed', async ({ page }) => {
    const errors = attachErrorTracker(page);
    createStockedDrop({ boxes: 0, mince: 0 });
    const { announcedLabel } = createAnnouncedDrop(3);
    const message = `Next drop ${announcedLabel}`;

    await page.goto('/');
    await expect(page.locator('body')).toContainText('This drop has sold out');
    await expect(page.locator('[data-drop-announced]').first()).toContainText(message);
    for (const el of await page.locator('[data-drop-announced]').all()) {
        await expect(el).toBeHidden({ timeout: 10_000 });
    }
    await expect(page.locator('body')).toContainText('This drop has sold out');
    errors.assertNoErrors();
});

test('tells people the drop has closed, and points to the wait list, when a date is announced', async ({ page }) => {
    const errors = attachErrorTracker(page);
    createStockedDrop({ closesAtOffsetSeconds: 4 });
    createAnnouncedDrop(7 * 86_400);

    await page.goto('/order');
    await expect(page.locator('body')).toContainText('Orders are open. Stock updates live as people order.');
    await expect(page.locator('body')).toContainText(
        'This drop has closed. Join the wait list and we’ll text you when the next one opens.',
        { timeout: 10_000 },
    );
    errors.assertNoErrors();
});
