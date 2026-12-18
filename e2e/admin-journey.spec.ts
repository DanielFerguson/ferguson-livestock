import { expect, test } from '@playwright/test';
import { attachErrorTracker, getSentSms, resetMocks, signInAsAdmin } from './helpers/browser';
import {
    createPaidOrder,
    createSmsMessage,
    createStockedDrop,
    createSubscriber,
    queryOne,
    resetDatabase,
    seedProducts,
    sqlLiteral,
} from './helpers/db';

test.beforeEach(async () => {
    resetDatabase();
    await resetMocks();
});

test('sends someone who is not signed in to the sign-in page', async ({ page }) => {
    const errors = attachErrorTracker(page);

    await page.goto('/admin');
    await expect(page).toHaveURL(/\/admin\/login$/);
    await expect(page.locator('body')).toContainText('Sign in');
    errors.assertNoErrors();
});

test('answers a text, flags it to come back to, and ticks it off', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await signInAsAdmin(page);

    const phone = '+61412345678';
    const janeId = createSubscriber({ firstName: 'Jane', phone });
    createSmsMessage({
        subscriberId: janeId,
        contactPhone: phone,
        direction: 'inbound',
        body: 'What time on Saturday?',
    });

    await page.goto(`/admin/conversations?phone=${encodeURIComponent(phone)}`);
    await expect(page.locator('body')).toContainText('What time on Saturday?');

    await page.locator('textarea').fill("Nine o'clock.");
    await page.getByRole('button', { name: 'Send', exact: true }).click();
    await expect(page.locator('body')).toContainText("Nine o'clock.");

    await page.getByRole('button', { name: 'Come back to' }).click();
    await expect(page.getByRole('button', { name: 'Clear flag' })).toBeVisible();

    await page.getByRole('button', { name: 'Done' }).click();
    await expect(page.getByRole('button', { name: 'Clear flag' })).toBeHidden();
    errors.assertNoErrors();

    const sent = await getSentSms();
    expect(sent.map((m) => ({ to: m.to, body: m.body }))).toEqual([{ to: phone, body: "Nine o'clock." }]);

    const state = queryOne<{ follow_up_at: string | null; done_at: string | null }>(
        `SELECT follow_up_at, done_at FROM conversation_states WHERE contact_phone = ${sqlLiteral(phone)}`,
    );
    expect(state?.follow_up_at).toBeNull();
    expect(state?.done_at).not.toBeNull();
});

test('filters conversations to the ones still waiting for an answer', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await signInAsAdmin(page);

    const waitingId = createSubscriber({ firstName: 'Waiting', phone: '+61411111111' });
    const answeredId = createSubscriber({ firstName: 'Answered', phone: '+61422222222' });

    createSmsMessage({
        subscriberId: waitingId,
        contactPhone: '+61411111111',
        direction: 'inbound',
        body: 'Is there any mince?',
        readAt: new Date().toISOString(),
    });
    createSmsMessage({
        subscriberId: answeredId,
        contactPhone: '+61422222222',
        direction: 'inbound',
        body: 'Thanks for the box',
        readAt: new Date().toISOString(),
        createdAtOffsetSeconds: -3600,
    });
    createSmsMessage({
        subscriberId: answeredId,
        contactPhone: '+61422222222',
        direction: 'outbound',
        body: 'You are welcome',
        createdAtOffsetSeconds: -1800,
    });

    await page.goto('/admin/conversations');
    await expect(page.locator('body')).toContainText('Is there any mince?');
    await expect(page.locator('body')).toContainText('You are welcome');

    await page.locator('select[aria-label="Show"]').selectOption('needs_reply');
    await expect(page.locator('body')).toContainText('Is there any mince?');
    await expect(page.locator('body')).not.toContainText('You are welcome');
    errors.assertNoErrors();
});

test('runs a drop pre-flight check and reports what needs fixing', async ({ page }) => {
    const errors = attachErrorTracker(page);
    seedProducts();
    await signInAsAdmin(page);

    const drop = queryOne<{ id: number }>(`
        INSERT INTO drops (name, opens_at, delivery_days, created_at, updated_at)
        VALUES ('Empty Drop', NOW() + INTERVAL '1 day', '[]'::jsonb, NOW(), NOW())
        RETURNING id
    `);
    if (!drop) {
        throw new Error('Failed to create empty drop');
    }

    await page.goto(`/admin/drops/${drop.id}/edit`);
    await page.getByRole('button', { name: 'Run pre-flight check' }).click();

    await expect(page.locator('body')).toContainText('Fix before opening');
    await expect(page.locator('body')).toContainText('Add at least one product to this drop.');
    errors.assertNoErrors();

    const updated = queryOne<{ preflight_ran_at: string | null }>(
        `SELECT preflight_ran_at FROM drops WHERE id = ${drop.id}`,
    );
    expect(updated?.preflight_ran_at).not.toBeNull();
});

test('marks a paid order fulfilled', async ({ page }) => {
    const errors = attachErrorTracker(page);
    const shop = createStockedDrop();
    const boxProduct = queryOne<{ id: number }>("SELECT id FROM products WHERE slug = 'beef-box-5kg'");
    if (!boxProduct) {
        throw new Error('Missing beef-box-5kg product');
    }
    const orderId = createPaidOrder(shop.dropId, shop.boxId, boxProduct.id);
    await signInAsAdmin(page);

    await page.goto(`/admin/orders/${orderId}`);
    await page.getByRole('button', { name: 'Mark fulfilled' }).click();
    await expect(page.locator('body')).toContainText('Marked fulfilled');
    errors.assertNoErrors();

    const updated = queryOne<{ status: string }>(`SELECT status FROM orders WHERE id = ${orderId}`);
    expect(updated?.status).toBe('fulfilled');
});

test('publishes an award, corrects it and removes it from the public record', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await signInAsAdmin(page);
    await page.getByRole('link', { name: 'Awards', exact: true }).click();
    await page.getByLabel('Animal name').fill('Ferguson Test');
    await page.getByLabel('Show or event').fill('Test Show');
    await page.getByLabel('Award title').fill('Champion Junior');
    await page.getByLabel('Feature on the show results page').check();
    await page.getByRole('button', { name: 'Publish award' }).click();
    await expect(page.getByLabel('Award title')).toHaveValue('');
    await expect(page.getByLabel('Show or event')).toHaveValue('Test Show');
    await page.getByRole('searchbox', { name: 'Search awards' }).fill('Ferguson Test');
    await page.getByRole('button', { name: 'Edit', exact: true }).click();
    await page.getByLabel('Award title').fill('Champion Senior');
    await page.getByRole('button', { name: 'Save changes' }).click();
    await expect(page.getByText('Champion Senior', { exact: true })).toBeVisible();
    await page.goto('/show-results');
    await expect(page.getByRole('heading', { name: 'Champion Senior', exact: true })).toBeVisible();
    await page.goto('/admin/awards');
    await page.getByRole('searchbox', { name: 'Search awards' }).fill('Ferguson Test');
    await page.getByRole('button', { name: 'Edit', exact: true }).click();
    await page.getByRole('button', { name: 'Delete', exact: true }).click();
    await page.getByRole('button', { name: 'Delete award' }).click();
    await expect(page.getByText('No awards found.')).toBeVisible();
    await page.goto('/show-results');
    await expect(page.locator('#results')).not.toContainText('Ferguson Test');
    errors.assertNoErrors();
});
