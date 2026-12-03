import { expect, test } from '@playwright/test';
import { attachErrorTracker, resetMocks, setStripeMockMode } from './helpers/browser';
import { createStockedDrop, queryAll, queryOne, resetDatabase } from './helpers/db';

interface OrderRow {
    status: string;
    total: number;
    via_early_access: boolean;
}

test.beforeEach(async () => {
    resetDatabase();
    await resetMocks();
});

test('takes a pickup order from choosing a box to a confirmed order', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await setStripeMockMode('pay');
    const shop = createStockedDrop({ boxes: 5 });

    await page.goto('/order');
    await expect(page.locator('body')).toContainText('5kg Beef Box');

    await page.locator(`input[name="box"][value="${shop.boxId}"]`).check();
    await page.locator('input[name="deliveryMethod"][value="pickup"]').check();
    await page.getByRole('button', { name: 'Continue to payment' }).click();

    await page.waitForURL('**/order-confirmed**');
    await expect(page.locator('body')).toContainText('Thank you for supporting our small family farm!');
    await expect(page.locator('body')).toContainText('Order confirmed, Jane!');
    await expect(page.locator('body')).toContainText('Your beef box is being prepared');
    errors.assertNoErrors();

    const orders = queryAll<OrderRow>('SELECT status, total, via_early_access FROM orders');
    expect(orders).toHaveLength(1);
    expect(orders[0].status).toBe('paid');
    expect(orders[0].total).toBe(16000);

    const boxItem = queryOne<{ available: number }>(`SELECT available FROM drop_items WHERE id = ${shop.boxId}`);
    expect(boxItem?.available).toBe(4);
});

test('takes a delivery order with extras and a delivery day', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await setStripeMockMode('pay');
    const shop = createStockedDrop({ boxes: 5, mince: 10 });

    await page.goto('/order');
    await page.locator(`input[name="box"][value="${shop.boxId}"]`).check();
    await page.locator('input[name="deliveryMethod"][value="delivery"]').check();
    await page.locator(`input[name="deliveryDay"][value="${shop.deliveryDays[0]}"]`).check();
    await page.locator('[aria-label="One more 500g Beef Mince"]').click();
    await page.locator('[aria-label="One more 500g Beef Mince"]').click();
    await page.getByRole('button', { name: 'Continue to payment' }).click();

    await page.waitForURL('**/order-confirmed**');
    await expect(page.locator('body')).toContainText('Thank you for supporting our small family farm!');
    errors.assertNoErrors();

    const orders = queryAll<OrderRow>('SELECT status, total, via_early_access FROM orders');
    expect(orders).toHaveLength(1);
    expect(orders[0].status).toBe('paid');
    expect(orders[0].total).toBe(16000 + 2 * 1200 + 1500);

    const minceItem = queryOne<{ available: number }>(`SELECT available FROM drop_items WHERE id = ${shop.minceId}`);
    expect(minceItem?.available).toBe(8);
});

test('puts the stock back and says so when the customer presses back on the payment page', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await setStripeMockMode('cancel');
    const shop = createStockedDrop({ boxes: 5 });

    await page.goto('/order');
    await page.locator(`input[name="box"][value="${shop.boxId}"]`).check();
    await page.locator('input[name="deliveryMethod"][value="pickup"]').check();
    await page.getByRole('button', { name: 'Continue to payment' }).click();

    await page.waitForURL('**/order');
    await expect(page.locator('body')).toContainText('Your order was cancelled and nothing was charged.');
    errors.assertNoErrors();

    const orders = queryAll<OrderRow>('SELECT status, total, via_early_access FROM orders');
    expect(orders).toHaveLength(1);
    expect(orders[0].status).toBe('expired');

    const boxItem = queryOne<{ available: number }>(`SELECT available FROM drop_items WHERE id = ${shop.boxId}`);
    expect(boxItem?.available).toBe(5);
});

test('leaves sold-out boxes off the order page, and says they have gone', async ({ page }) => {
    const errors = attachErrorTracker(page);
    const shop = createStockedDrop({ boxes: 0 });

    await page.goto('/order');
    await expect(page.locator('body')).toContainText('The boxes have sold out. Extras can still be ordered below.');
    await expect(page.locator(`label:has(input[name="box"][value="${shop.boxId}"])`)).toBeHidden();
    errors.assertNoErrors();
});

test('shows the same sold-out box on the beef boxes page', async ({ page }) => {
    const errors = attachErrorTracker(page);
    createStockedDrop({ boxes: 0 });

    await page.goto('/');
    errors.assertNoErrors();

    await page.goto('/beef-boxes');
    await expect(page.locator('body')).toContainText('Sold out');
    errors.assertNoErrors();
});

test('sends someone who has nothing to confirm back to the order page', async ({ page }) => {
    const errors = attachErrorTracker(page);

    await page.goto('/order-confirmed');
    await expect(page).toHaveURL(/\/order$/);

    await page.goto('/checkout/cancel');
    await expect(page).toHaveURL(/\/order$/);
    errors.assertNoErrors();
});

test('takes an early-access order on a drop the public cannot see yet', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await setStripeMockMode('pay');
    const token = 'early_e2e_secret_1';
    const shop = createStockedDrop({
        boxes: 5,
        published: false,
        opensAtOffsetSeconds: 7 * 86_400,
        earlyAccessToken: token,
    });

    await page.goto('/order');
    await expect(page.locator('body')).not.toContainText('5kg Beef Box');

    await page.goto(`/early/${token}`);
    await expect(page.locator('body')).toContainText('Early access');
    await expect(page.locator('body')).toContainText('5 left');

    await page.locator(`input[name="box"][value="${shop.boxId}"]`).check();
    await page.locator('input[name="deliveryMethod"][value="pickup"]').check();
    await page.getByRole('button', { name: 'Continue to payment' }).click();

    await page.waitForURL('**/order-confirmed**');
    await expect(page.locator('body')).toContainText('Order confirmed, Jane!');
    errors.assertNoErrors();

    const orders = queryAll<OrderRow>('SELECT status, total, via_early_access FROM orders');
    expect(orders).toHaveLength(1);
    expect(orders[0].via_early_access).toBe(true);

    const boxItem = queryOne<{ available: number }>(`SELECT available FROM drop_items WHERE id = ${shop.boxId}`);
    expect(boxItem?.available).toBe(4);
});
