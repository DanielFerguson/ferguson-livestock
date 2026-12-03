/// <reference types="node" />
import fs from 'node:fs';
import { chromium, defineConfig, devices } from '@playwright/test';

function resolveChromiumExecutablePath(): string | undefined {
    if (process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH) {
        return process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH;
    }

    try {
        const defaultPath = chromium.executablePath();
        if (defaultPath && fs.existsSync(defaultPath)) {
            return undefined;
        }
    } catch {
        // Fall through to system browser candidates.
    }

    const candidates = [
        '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
        '/Applications/Chromium.app/Contents/MacOS/Chromium',
        '/usr/bin/chromium',
        '/usr/bin/google-chrome',
    ];

    return candidates.find((candidate) => fs.existsSync(candidate));
}

function resolveE2eDatabaseUrl(): string {
    if (process.env.E2E_DATABASE_URL) {
        return process.env.E2E_DATABASE_URL;
    }
    const base = process.env.TEST_DATABASE_URL || process.env.DATABASE_URL;
    if (base) {
        const parsed = new URL(base);
        parsed.pathname = '/ferguson_livestock_e2e';
        return parsed.toString();
    }
    return 'postgres://root@127.0.0.1:5432/ferguson_livestock_e2e';
}

const DATABASE_URL = resolveE2eDatabaseUrl();

const BASE_URL = 'http://localhost:4100';
const MOCK_URL = 'http://127.0.0.1:4199';
const CHROMIUM_EXECUTABLE = resolveChromiumExecutablePath();

export default defineConfig({
    testDir: './e2e',
    fullyParallel: false,
    workers: 1,
    retries: process.env.CI ? 1 : 0,
    timeout: 45_000,
    expect: {
        timeout: 10_000,
    },
    reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : 'list',
    use: {
        baseURL: BASE_URL,
        trace: 'on-first-retry',
        screenshot: 'only-on-failure',
    },
    projects: [
        {
            name: 'chromium',
            use: {
                ...devices['Desktop Chrome'],
                ...(CHROMIUM_EXECUTABLE ? { launchOptions: { executablePath: CHROMIUM_EXECUTABLE } } : {}),
            },
        },
    ],
    webServer: [
        {
            command: 'node e2e/helpers/mock-server.mjs',
            url: `${MOCK_URL}/__health`,
            reuseExistingServer: !process.env.CI,
            timeout: 15_000,
            env: {
                E2E_MOCK_PORT: '4199',
            },
        },
        {
            command: 'node e2e/helpers/start-server.mjs',
            url: `${BASE_URL}/up`,
            reuseExistingServer: !process.env.CI,
            timeout: 120_000,
            env: {
                APP_ENV: 'testing',
                APP_DEBUG: 'true',
                APP_KEY: 'base64:MDEyMzQ1Njc4OTAxMjM0NTY3ODkwMTIzNDU2Nzg5MDE=',
                APP_URL: BASE_URL,
                SHOP_URL: BASE_URL,
                SHOP_ADMIN_EMAIL: 'daniel@example.com',
                SHOP_ADMIN_PHONE: '+61400000000',
                SHOP_DROP_POLL_MS: '300',
                DB_CONNECTION: 'postgres',
                DATABASE_URL,
                CACHE_STORE: 'database',
                SESSION_DRIVER: 'database',
                QUEUE_CONNECTION: 'sync',
                WORKFLOW_STORE: 'database',
                MAIL_MAILER: 'log',
                STRIPE_SECRET: 'sk_test_e2e',
                STRIPE_WEBHOOK_SECRET: 'whsec_e2e',
                STRIPE_API_BASE: `${MOCK_URL}/v1`,
                TWILIO_ACCOUNT_SID: 'AC_e2e',
                TWILIO_AUTH_TOKEN: 'twilio_e2e_token',
                TWILIO_FROM_NUMBER: '+61400000000',
                TWILIO_API_BASE: `${MOCK_URL}/2010-04-01`,
                VAPID_PUBLIC_KEY:
                    'BPl86rmiY95h4CUWHMF0H94xRJlYedfIgmIQeshT_HUUNbsA2ZSsOc7RRiJLGDglJCXl-ZL1hwvmZuXTUj-Yyv8',
                VAPID_PRIVATE_KEY: 'PrivateKey',
                OTEL_SDK_DISABLED: 'true',
                INERTIA_SSR: 'false',
                E2E_PORT: '4100',
            },
        },
    ],
});
