import { expect, type CDPSession, type Page } from '@playwright/test';
import { ADMIN_EMAIL, ADMIN_PASSWORD, MOCK_URL, enrollAdminWithRecoveryCodes } from './db';

export interface ErrorTracker {
    assertNoErrors: () => void;
}

export interface ErrorTrackerOptions {
    ignore404ConsoleError?: boolean;
    ignore409ConsoleError?: boolean;
}

export function attachErrorTracker(page: Page, options: ErrorTrackerOptions = {}): ErrorTracker {
    const pageErrors: string[] = [];
    const consoleErrors: string[] = [];

    page.on('pageerror', (err) => {
        pageErrors.push(err.message);
    });
    page.on('console', (msg) => {
        if (msg.type() === 'error') {
            const text = msg.text();
            if (options.ignore404ConsoleError && text.includes('status of 404')) {
                return;
            }
            if (options.ignore409ConsoleError && text.includes('status of 409')) {
                return;
            }
            consoleErrors.push(text);
        }
    });

    return {
        assertNoErrors: () => {
            expect(pageErrors, `Unexpected page errors: ${pageErrors.join('\n')}`).toEqual([]);
            expect(consoleErrors, `Unexpected console errors: ${consoleErrors.join('\n')}`).toEqual([]);
        },
    };
}

export async function resetMocks(): Promise<void> {
    await fetch(`${MOCK_URL}/__control/reset`, { method: 'POST' });
}

export async function setStripeMockMode(mode: 'pay' | 'cancel'): Promise<void> {
    await fetch(`${MOCK_URL}/__control/mode`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ mode }),
    });
}

export interface RecordedSms {
    to: string;
    from: string;
    body: string;
    sid: string;
}

export async function getSentSms(): Promise<RecordedSms[]> {
    const res = await fetch(`${MOCK_URL}/__control/sms`);
    const data = (await res.json()) as { sent: RecordedSms[] };
    return data.sent;
}

export async function signInAsAdmin(page: Page): Promise<string[]> {
    const recoveryCodes = enrollAdminWithRecoveryCodes(ADMIN_EMAIL, ADMIN_PASSWORD);

    await page.goto('/admin/login');
    await page.fill('input[name="email"]', ADMIN_EMAIL);
    await page.fill('input[name="password"]', ADMIN_PASSWORD);
    await page.getByRole('button', { name: 'Sign in with password' }).click();

    await page.waitForURL('**/admin/auth/challenge');
    await page.fill('input[name="code"]', recoveryCodes[0]);
    await page.getByRole('button', { name: 'Verify recovery code' }).click();
    await page.waitForURL('**/admin');

    return recoveryCodes.slice(1);
}

export async function attachVirtualAuthenticator(page: Page): Promise<{
    cdp: CDPSession;
    authenticatorId: string;
}> {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('WebAuthn.enable');
    const { authenticatorId } = await cdp.send('WebAuthn.addVirtualAuthenticator', {
        options: {
            protocol: 'ctap2',
            transport: 'internal',
            hasResidentKey: true,
            hasUserVerification: true,
            isUserVerified: true,
            automaticPresenceSimulation: true,
        },
    });
    return { cdp, authenticatorId };
}
