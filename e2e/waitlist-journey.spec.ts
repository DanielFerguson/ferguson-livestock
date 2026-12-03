import { expect, test } from '@playwright/test';
import { attachErrorTracker } from './helpers/browser';
import { queryAll, resetDatabase } from './helpers/db';

interface SubscriberRow {
    first_name: string | null;
    phone: string;
    postcode: string | null;
    unsubscribed_at: string | null;
}

test.beforeEach(() => {
    resetDatabase();
});

test('signs someone up from the home page and thanks them by name', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await page.goto('/');

    const form = page.locator('form[action$="/waitlist"]');
    await form.locator('input[name="first_name"]').fill('Sam');
    await form.locator('input[name="phone"]').fill('0412 345 678');
    await form.locator('input[name="postcode"]').fill('3350');
    await form.locator('input[name="sms_consent"]').check();
    await form.locator('button[type="submit"]').click();

    await page.waitForURL('**/thank-you');
    await expect(page.locator('body')).toContainText('Thanks for joining, Sam!');
    errors.assertNoErrors();

    const rows = queryAll<SubscriberRow>('SELECT first_name, phone, postcode, unsubscribed_at FROM subscribers');
    expect(rows).toHaveLength(1);
    expect(rows[0].first_name).toBe('Sam');
    expect(rows[0].phone).toBe('+61412345678');
    expect(rows[0].unsubscribed_at).toBeNull();
});

test('explains what is wrong with a mobile number it cannot text, and keeps what was typed', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await page.goto('/');

    const form = page.locator('form[action$="/waitlist"]');
    await form.locator('input[name="first_name"]').fill('Sam');
    await form.locator('input[name="phone"]').fill('123');
    await form.locator('input[name="postcode"]').fill('3350');
    await form.locator('input[name="sms_consent"]').check();
    await form.locator('button[type="submit"]').click();

    await expect(page.locator('body')).toContainText('Please enter an Australian mobile number');
    await expect(page.locator('#waitlist-first_name')).toHaveValue('Sam');
    errors.assertNoErrors();

    const rows = queryAll<SubscriberRow>('SELECT first_name, phone, postcode, unsubscribed_at FROM subscribers');
    expect(rows).toHaveLength(0);
});

test('signs someone up from the order page while no drop is open', async ({ page }) => {
    const errors = attachErrorTracker(page);
    await page.goto('/order');

    const form = page.locator('form[action$="/waitlist"]');
    await form.locator('input[name="first_name"]').fill('Alex');
    await form.locator('input[name="phone"]').fill('0498 765 432');
    await form.locator('input[name="postcode"]').fill('3351');
    await form.locator('input[name="sms_consent"]').check();
    await form.locator('button[type="submit"]').click();

    await page.waitForURL('**/thank-you');
    await expect(page.locator('body')).toContainText('Thanks for joining, Alex!');
    errors.assertNoErrors();

    const rows = queryAll<SubscriberRow>('SELECT first_name, phone, postcode, unsubscribed_at FROM subscribers');
    expect(rows).toHaveLength(1);
    expect(rows[0].phone).toBe('+61498765432');
});
