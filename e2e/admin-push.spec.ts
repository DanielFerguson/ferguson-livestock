import { expect, test } from '@playwright/test';
import { attachErrorTracker, signInAsAdmin } from './helpers/browser';
import { resetDatabase } from './helpers/db';

test.beforeEach(() => {
    resetDatabase();
});

test('starts the notifications control and registers the service worker for the whole admin', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await signInAsAdmin(page);

    await page.goto('/admin/conversations');

    const scope = await page.evaluate(async () => {
        await Promise.race([
            navigator.serviceWorker.ready,
            new Promise<void>((resolve) => {
                setTimeout(resolve, 5000);
            }),
        ]);
        const reg = await navigator.serviceWorker.getRegistration('/admin');
        return reg?.scope ?? null;
    });

    expect(scope).toBeTruthy();
    expect(scope?.endsWith('/admin')).toBe(true);

    await page.getByRole('button', { name: 'Notifications' }).click();
    await expect(page.locator('[role="menu"]')).not.toContainText('One moment…', { timeout: 5000 });
    await expect(page.locator('[role="menu"]')).toContainText(/doesn’t get notifications|Notifications are blocked/);

    errors.assertNoErrors();
});

test('takes the warning banner down when the push script says this phone is signed up', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await signInAsAdmin(page);

    await page.goto('/admin/conversations');

    const banner = page.locator('text=No phone gets a notification for new texts');
    await expect(banner).toBeVisible();

    await page.evaluate(() => {
        window.dispatchEvent(new CustomEvent('push-subscribed'));
    });

    await expect(banner).toBeHidden();
    errors.assertNoErrors();
});
