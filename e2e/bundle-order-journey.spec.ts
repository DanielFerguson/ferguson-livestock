import { expect, test } from '@playwright/test';
import { attachErrorTracker, resetMocks, setStripeMockMode } from './helpers/browser';
import { clearCache, createStockedDrop, execSql, queryAll, queryOne, resetDatabase } from './helpers/db';

const MORE_PACKS = '[aria-label="One more 5kg Mince Pack"]';
const MORE_MINCE = '[aria-label="One more 500g Beef Mince"]';

test.beforeEach(async () => {
    resetDatabase();
    await resetMocks();
});

test('takes a 10kg box order through to confirmation, using two 5kg boxes of stock', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await setStripeMockMode('pay');
    const shop = createStockedDrop({ boxes: 5 });

    await page.goto('/order');
    await expect(page.locator('body')).toContainText('10kg Beef Box');
    await page.locator(`input[name="box"][value="${shop.largeBoxId}"]`).check();
    await page.locator('input[name="deliveryMethod"][value="pickup"]').check();
    await page.getByRole('button', { name: 'Continue to payment' }).click();

    await page.waitForURL('**/order-confirmed**');
    await expect(page.locator('body')).toContainText('Order confirmed, Jane!');
    errors.assertNoErrors();

    const order = queryOne<{ status: string; total: number }>('SELECT status, total FROM orders');
    expect(order?.status).toBe('paid');
    expect(order?.total).toBe(27500);

    const boxItem = queryOne<{ available: number }>(`SELECT available FROM drop_items WHERE id = ${shop.boxId}`);
    expect(boxItem?.available).toBe(3);
});

test('takes a 5kg mince pack order through to confirmation, using ten 500g packs of stock', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await setStripeMockMode('pay');
    const shop = createStockedDrop({ mince: 40, includeMincePack: true });

    await page.goto('/order');
    await expect(page.locator('body')).toContainText('5kg Mince Pack');
    await page.locator(MORE_PACKS).click();
    await page.locator('input[name="deliveryMethod"][value="pickup"]').check();
    await page.getByRole('button', { name: 'Continue to payment' }).click();

    await page.waitForURL('**/order-confirmed**');
    errors.assertNoErrors();

    const order = queryOne<{ total: number }>('SELECT total FROM orders');
    expect(order?.total).toBe(11000);

    const minceItem = queryOne<{ available: number }>(`SELECT available FROM drop_items WHERE id = ${shop.minceId}`);
    expect(minceItem?.available).toBe(30);
});

test('stops a customer adding more mince than a pack and 500g packs can share', async ({ page }) => {
    const errors = attachErrorTracker(page);
    createStockedDrop({ mince: 12, includeMincePack: true });

    await page.goto('/order');
    await page.locator(MORE_PACKS).click();
    await page.locator(MORE_MINCE).click();
    await page.locator(MORE_MINCE).click();

    await expect(page.locator(MORE_MINCE)).toBeDisabled();
    await expect(page.locator(MORE_PACKS)).toBeDisabled();
    errors.assertNoErrors();
});

test('trims a pack to what the mince can still cover while the page is open', async ({ page }) => {
    const errors = attachErrorTracker(page);
    const shop = createStockedDrop({ mince: 40, includeMincePack: true });

    await page.goto('/order');
    await page.locator(MORE_PACKS).click();
    await page.locator(MORE_PACKS).click();

    execSql(`UPDATE drop_items SET available = 15 WHERE id = ${shop.minceId};`);
    clearCache();

    await expect(page.locator('body')).toContainText(
        'There are only 1 of the 5kg Mince Pack left, so we’ve changed your order to 1.',
    );
    errors.assertNoErrors();
});

test('trims a pack and 500g packs together when checkout finds the mince gone, so trying again works', async ({
    page,
}) => {
    const errors = attachErrorTracker(page, { ignore409ConsoleError: true });
    await setStripeMockMode('pay');
    const shop = createStockedDrop({ mince: 14, includeMincePack: true });

    let freezeStock = true;
    await page.route('**/api/drop', async (route) => {
        if (freezeStock) {
            await route.fulfill({
                status: 200,
                contentType: 'application/json',
                body: JSON.stringify({
                    drop: {
                        id: shop.dropId,
                        name: 'Demo drop',
                        state: 'live',
                        opens_at: new Date(Date.now() - 3600_000).toISOString(),
                        closes_at: null,
                    },
                    announced: null,
                    server_time: new Date().toISOString(),
                    items: {
                        'beef-box-5kg': { available: 5, max: 1, pool: 'beef-box-5kg', units: 1 },
                        'beef-box-10kg': { available: 2, max: 1, pool: 'beef-box-5kg', units: 2 },
                        'beef-mince-500g': { available: 14, max: 10, pool: 'beef-mince-500g', units: 1 },
                        'beef-mince-5kg': { available: 1, max: 5, pool: 'beef-mince-500g', units: 10 },
                    },
                    held: 0,
                }),
            });
            return;
        }
        await route.continue();
    });

    await page.goto('/order');
    await page.locator(MORE_PACKS).click();
    await page.locator(MORE_MINCE).click();
    await page.locator(MORE_MINCE).click();
    await page.locator(MORE_MINCE).click();
    await page.locator('input[name="deliveryMethod"][value="pickup"]').check();

    // Someone else buys mince before this customer hits Continue to payment.
    execSql(`UPDATE drop_items SET available = 11 WHERE id = ${shop.minceId};`);
    clearCache();

    await page.getByRole('button', { name: 'Continue to payment' }).click();
    await expect(page.locator('body')).toContainText(
        'There are only 1 of the 500g Beef Mince left, so we’ve changed your order to 1.',
    );
    await expect(page).toHaveURL(/\/order$/);
    expect(queryAll('SELECT id FROM orders')).toHaveLength(0);

    freezeStock = false;
    await page.getByRole('button', { name: 'Continue to payment' }).click();
    await page.waitForURL('**/order-confirmed**');
    errors.assertNoErrors();

    const order = queryOne<{ status: string }>('SELECT status FROM orders');
    expect(order?.status).toBe('paid');
    const minceItem = queryOne<{ available: number }>(`SELECT available FROM drop_items WHERE id = ${shop.minceId}`);
    expect(minceItem?.available).toBe(0);
});

test('takes a box off the order, and says so, when someone else buys the last one before this customer pays', async ({
    page,
}) => {
    const errors = attachErrorTracker(page, { ignore409ConsoleError: true });
    const shop = createStockedDrop({ boxes: 1 });

    await page.route('**/api/drop', async (route) => {
        await route.fulfill({
            status: 200,
            contentType: 'application/json',
            body: JSON.stringify({
                drop: {
                    id: shop.dropId,
                    name: 'Demo drop',
                    state: 'live',
                    opens_at: new Date(Date.now() - 3600_000).toISOString(),
                    closes_at: null,
                },
                announced: null,
                server_time: new Date().toISOString(),
                items: {
                    'beef-box-5kg': { available: 1, max: 1, pool: 'beef-box-5kg', units: 1 },
                    'beef-box-10kg': { available: 0, max: 1, pool: 'beef-box-5kg', units: 2 },
                    'beef-mince-500g': { available: 10, max: 10, pool: 'beef-mince-500g', units: 1 },
                },
                held: 0,
            }),
        });
    });

    await page.goto('/order');
    await page.locator(`input[name="box"][value="${shop.boxId}"]`).check();
    await page.locator('input[name="deliveryMethod"][value="pickup"]').check();

    // Another customer reserves the last box.
    execSql(`
        UPDATE drop_items SET available = 0 WHERE id = ${shop.boxId};
        INSERT INTO orders (public_id, drop_id, status, payment_method, delivery_method, total, expires_at, created_at, updated_at)
        VALUES ('01J9E2ECOMPETING0000000000', ${shop.dropId}, 'pending', 'stripe', 'pickup', 16000, NOW() + INTERVAL '15 minutes', NOW(), NOW());
    `);
    clearCache();

    await page.getByRole('button', { name: 'Continue to payment' }).click();
    await expect(page.locator('body')).toContainText(
        'The 5kg Beef Box just sold out, so we’ve taken it off your order.',
    );
    await expect(page).toHaveURL(/\/order$/);
    expect(queryAll('SELECT id FROM orders')).toHaveLength(1);
    errors.assertNoErrors();
});

test('lets a customer on a phone order a 10kg box', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await setStripeMockMode('pay');
    const shop = createStockedDrop({ boxes: 5 });

    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto('/order');
    await page.locator(`input[name="box"][value="${shop.largeBoxId}"]`).check();
    await page.locator('input[name="deliveryMethod"][value="pickup"]').check();
    await page.getByRole('button', { name: 'Continue to payment' }).click();

    await page.waitForURL('**/order-confirmed**');
    errors.assertNoErrors();

    const order = queryOne<{ status: string }>('SELECT status FROM orders');
    expect(order?.status).toBe('paid');
});

test('fills in what is left on the cached beef boxes page, which prints no count of its own', async ({ page }) => {
    const errors = attachErrorTracker(page);
    createStockedDrop({ boxes: 3 });

    await page.goto('/beef-boxes');
    await expect(page.locator('body')).toContainText('3 left');
    errors.assertNoErrors();
});
