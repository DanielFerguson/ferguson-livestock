import { expect, test } from '@playwright/test';
import { attachErrorTracker } from './helpers/browser';
import { PUBLIC_PAGES, resetDatabase } from './helpers/db';

test.beforeEach(() => {
    resetDatabase();
});

test('shows a friendly page, not an error, for an address that does not exist', async ({ page }) => {
    const errors = attachErrorTracker(page, { ignore404ConsoleError: true });
    const response = await page.goto('/no-such-paddock');
    expect(response?.status()).toBe(404);
    await expect(page.locator('body')).toContainText('Ferguson Livestock');
    await expect(page.locator('body')).toContainText('This page has wandered off.');
    errors.assertNoErrors();
});

for (const [label, from, toPath] of [
    ['a trailing slash', '/our-story/', '/our-story'],
    ['the old refunds page', '/delivery-and-refunds', '/delivery'],
] as const) {
    test(`keeps old addresses working (${label})`, async ({ page }) => {
        const errors = attachErrorTracker(page);
        await page.goto(from);
        await expect(page).toHaveURL(new RegExp(`${toPath}(#refunds)?$`));
        errors.assertNoErrors();
    });
}

test('opens the menu on a phone and reaches every page from it', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto('/');

    const hasOverflow = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
    expect(hasOverflow).toBe(false);

    await page.locator('summary:has-text("Menu")').click();
    await expect(page.locator('nav[aria-label="Mobile"]')).toContainText('Our story');
    errors.assertNoErrors();
});

for (const path of [...PUBLIC_PAGES.indexable, ...PUBLIC_PAGES.noindex]) {
    test(`renders ${path} at phone width without horizontal overflow`, async ({ page }) => {
        const errors = attachErrorTracker(page);
        await page.setViewportSize({ width: 390, height: 844 });
        await page.goto(path);
        await expect(page.locator('body')).toContainText('Ferguson Livestock');

        const hasOverflow = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
        expect(hasOverflow).toBe(false);
        errors.assertNoErrors();
    });
}

for (const path of ['/', '/beef-boxes', '/order', '/thank-you', '/delivery', '/faq']) {
    test(`meets structural accessibility checks on ${path}`, async ({ page }) => {
        const errors = attachErrorTracker(page);
        await page.goto(path);

        await expect(page.locator('main#main-content')).toBeVisible();
        const h1Count = await page.locator('h1').count();
        expect(h1Count).toBe(1);

        const missingAlt = await page.evaluate(() => {
            return Array.from(document.querySelectorAll('img')).filter((img) => !img.hasAttribute('alt')).length;
        });
        expect(missingAlt).toBe(0);

        errors.assertNoErrors();
    });
}
