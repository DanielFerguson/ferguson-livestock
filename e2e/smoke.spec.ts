import { expect, test } from '@playwright/test';
import { attachErrorTracker } from './helpers/browser';
import { PUBLIC_PAGES, resetDatabase } from './helpers/db';

test.beforeEach(() => {
    resetDatabase();
});

for (const path of [...PUBLIC_PAGES.indexable, ...PUBLIC_PAGES.noindex]) {
    test(`renders ${path} in a real browser without errors`, async ({ page }) => {
        const errors = attachErrorTracker(page);
        await page.goto(path);
        await expect(page.locator('body')).toContainText('Ferguson Livestock');
        errors.assertNoErrors();
    });
}
