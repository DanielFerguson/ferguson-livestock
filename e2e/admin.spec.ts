import { expect, test } from '@playwright/test';
import { attachErrorTracker, attachVirtualAuthenticator, signInAsAdmin } from './helpers/browser';
import {
    createPaidOrder,
    createSmsBroadcast,
    createSmsMessage,
    createStockedDrop,
    createSubscriber,
    queryOne,
    resetDatabase,
} from './helpers/db';

test.beforeEach(() => {
    resetDatabase();
});

test('enrolls and signs in with a passkey using the virtual WebAuthn authenticator', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await signInAsAdmin(page);

    const { cdp } = await attachVirtualAuthenticator(page);

    await page.goto('/admin/passkeys');
    await page.fill('#passkey_name', 'Playwright Passkey');
    await page.getByRole('button', { name: 'Add passkey' }).click();

    await expect(page.locator('body')).toContainText('Playwright Passkey');

    await page.getByRole('button', { name: 'Log out' }).click();
    await page.waitForURL('**/admin/login');

    await expect(page.getByRole('button', { name: 'Sign in with a passkey' })).toBeVisible();
    await page.getByRole('button', { name: 'Sign in with a passkey' }).click();

    await page.waitForURL('**/admin');
    await expect(page.locator('h1')).toContainText('Dashboard');
    await cdp.detach();
    errors.assertNoErrors();
});

test('renders the admin pages in a real browser without errors', async ({ page }) => {
    const errors = attachErrorTracker(page);
    const shop = createStockedDrop();
    await signInAsAdmin(page);

    const largeProduct = queryOne<{ id: number }>("SELECT id FROM products WHERE slug = 'beef-box-10kg'");
    if (!largeProduct) {
        throw new Error('Missing beef-box-10kg product');
    }

    for (const url of [
        '/admin',
        '/admin/drops',
        '/admin/drops/create',
        `/admin/drops/${shop.dropId}/edit`,
        '/admin/products',
        `/admin/products/${largeProduct.id}/edit`,
    ]) {
        await page.goto(url);
        await expect(page.locator('h1')).toBeVisible();
    }
    errors.assertNoErrors();
});

test('renders the order pages in a real browser without errors', async ({ page }) => {
    const errors = attachErrorTracker(page);
    const shop = createStockedDrop();
    const boxProduct = queryOne<{ id: number }>("SELECT id FROM products WHERE slug = 'beef-box-5kg'");
    if (!boxProduct) {
        throw new Error('Missing beef-box-5kg product');
    }
    const orderId = createPaidOrder(shop.dropId, shop.boxId, boxProduct.id);
    await signInAsAdmin(page);

    for (const url of [
        '/admin/orders',
        `/admin/orders/${orderId}`,
        `/admin/orders/delivery-run/${shop.dropId}`,
        '/admin/stripe-events',
    ]) {
        await page.goto(url);
        await expect(page.locator('body')).toContainText('Ferguson Livestock');
    }
    errors.assertNoErrors();
});

test('renders the texting pages in a real browser without errors', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await signInAsAdmin(page);

    const subscriberId = createSubscriber({ firstName: 'Jess', phone: '+61412345678' });
    const sentId = createSmsBroadcast({ body: 'Sent drop alert', sent: true });
    createSmsMessage({
        subscriberId,
        contactPhone: '+61412345678',
        broadcastId: sentId,
        direction: 'outbound',
        body: 'Sent drop alert',
    });
    createSmsMessage({
        subscriberId,
        contactPhone: '+61412345678',
        direction: 'inbound',
        body: 'What time Saturday?',
    });
    const draftId = createSmsBroadcast({ body: 'Draft drop alert', sent: false });

    for (const url of [
        '/admin/subscribers',
        `/admin/subscribers/${subscriberId}/edit`,
        '/admin/sms-broadcasts',
        '/admin/sms-broadcasts/create',
        `/admin/sms-broadcasts/${draftId}`,
        `/admin/sms-broadcasts/${draftId}/edit`,
        `/admin/sms-broadcasts/${sentId}`,
        '/admin/conversations',
        `/admin/conversations?phone=${encodeURIComponent('+61412345678')}`,
    ]) {
        await page.goto(url);
        await expect(page.locator('h1')).toBeVisible();
    }
    errors.assertNoErrors();
});

test('shows the logo, the site fonts and the admin theme on the dashboard', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await signInAsAdmin(page);

    await page.goto('/admin');
    await expect(page.locator('aside img[src="/android-chrome-192x192.png"]')).toBeVisible();
    await expect
        .poll(() =>
            page.evaluate(() => {
                const img = document.querySelector<HTMLImageElement>('aside img[src="/android-chrome-192x192.png"]');
                return img !== null && img.complete && img.naturalWidth > 0;
            }),
        )
        .toBe(true);

    const headingFontOk = await page.evaluate(() => {
        const h1 = document.querySelector('h1');
        return h1 !== null && getComputedStyle(h1).fontFamily.includes('Cormorant Garamond');
    });
    expect(headingFontOk).toBe(true);

    const fontFacesLoaded = await page.evaluate(async () => {
        const faces = await document.fonts.load('600 1em "Cormorant Garamond"');
        return faces.length > 0;
    });
    expect(fontFacesLoaded).toBe(true);

    errors.assertNoErrors();
});
