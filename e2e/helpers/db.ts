/// <reference types="node" />
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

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

export const DATABASE_URL = resolveE2eDatabaseUrl();

export const APP_KEY = 'base64:MDEyMzQ1Njc4OTAxMjM0NTY3ODkwMTIzNDU2Nzg5MDE=';
export const ADMIN_EMAIL = 'daniel@example.com';
export const ADMIN_PASSWORD = 'e2e-admin-password-123';
export const BASE_URL = 'http://localhost:4100';
export const MOCK_URL = 'http://127.0.0.1:4199';

export const PUBLIC_PAGES = {
    indexable: ['/', '/beef-boxes', '/contact', '/delivery', '/faq', '/our-story', '/privacy', '/show-results'],
    noindex: ['/order', '/thank-you'],
};

function resolveBinary(): string | null {
    if (process.env.E2E_BINARY) {
        return process.env.E2E_BINARY;
    }

    const rootDir = process.cwd();
    const candidates = [
        path.join(rootDir, 'target/release/ferguson-livestock'),
        path.join(rootDir, 'target/debug/ferguson-livestock'),
        '/tmp/cargo-build/ferguson-livestock/release/ferguson-livestock',
        '/tmp/cargo-build/ferguson-livestock/debug/ferguson-livestock',
    ];

    for (const candidate of candidates) {
        if (fs.existsSync(candidate)) {
            return candidate;
        }
    }

    return null;
}

function appEnv(): NodeJS.ProcessEnv {
    return {
        ...process.env,
        APP_ENV: 'testing',
        APP_DEBUG: 'true',
        APP_KEY,
        APP_URL: BASE_URL,
        SHOP_URL: BASE_URL,
        SHOP_ADMIN_EMAIL: ADMIN_EMAIL,
        SHOP_ADMIN_PHONE: '+61400000000',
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
        VAPID_PUBLIC_KEY: 'BPl86rmiY95h4CUWHMF0H94xRJlYedfIgmIQeshT_HUUNbsA2ZSsOc7RRiJLGDglJCXl-ZL1hwvmZuXTUj-Yyv8',
        VAPID_PRIVATE_KEY: 'PrivateKey',
        OTEL_SDK_DISABLED: 'true',
        INERTIA_SSR: 'false',
    };
}

export function runLaravel(args: string[]): string {
    const bin = resolveBinary();
    if (bin) {
        return execFileSync(bin, args, { env: appEnv(), encoding: 'utf8' });
    }
    return execFileSync('cargo', ['run', '--quiet', '--', ...args], { env: appEnv(), encoding: 'utf8' });
}

export function execSql(sql: string): string {
    const pgOptions = process.env.PGOPTIONS ? `${process.env.PGOPTIONS} -c timezone=UTC` : '-c timezone=UTC';
    return execFileSync('psql', [DATABASE_URL, '-v', 'ON_ERROR_STOP=1', '-t', '-A', '-f', '-'], {
        input: sql,
        encoding: 'utf8',
        env: { ...process.env, PGOPTIONS: pgOptions },
    });
}

export function queryAll<T = Record<string, unknown>>(sql: string): T[] {
    const wrapped = `WITH t AS (${sql.replace(/;\s*$/, '')}) SELECT COALESCE(json_agg(t), '[]'::json)::text FROM t;`;
    const out = execSql(wrapped).trim();
    if (!out) {
        return [];
    }
    return JSON.parse(out) as T[];
}

export function queryOne<T = Record<string, unknown>>(sql: string): T | null {
    const rows = queryAll<T>(sql);
    return rows.length > 0 ? rows[0] : null;
}

export function sqlLiteral(value: string): string {
    return `'${value.replace(/'/g, "''")}'`;
}

export function clearCache(): void {
    execSql('DELETE FROM cache; DELETE FROM cache_locks;');
}

export function resetDatabase(): void {
    execSql(`
        TRUNCATE TABLE
            order_feedback,
            order_items,
            orders,
            drop_items,
            drops,
            bundles,
            products,
            sms_messages,
            sms_broadcasts,
            conversation_states,
            subscribers,
            stripe_events,
            mcp_tokens,
            push_subscriptions,
            webauthn_credentials,
            notifications,
            users,
            sessions,
            cache,
            cache_locks,
            jobs,
            failed_jobs
        RESTART IDENTITY CASCADE;
    `);
}

export function seedProducts(): void {
    runLaravel(['db:seed', 'products', '--force']);
}

export interface StockedDropOptions {
    name?: string;
    boxes?: number;
    mince?: number;
    opensAtOffsetSeconds?: number;
    closesAtOffsetSeconds?: number | null;
    published?: boolean;
    announced?: boolean;
    earlyAccessToken?: string | null;
    includeMincePack?: boolean;
}

export interface StockedDrop {
    dropId: number;
    boxId: number;
    largeBoxId: number;
    minceId: number;
    mincePackId: number | null;
    deliveryId: number;
    deliveryDays: string[];
    earlyAccessToken: string | null;
}

export function nextSaturdayIso(): string {
    const now = new Date();
    const daysUntilSat = (6 - now.getUTCDay() + 7) % 7 || 7;
    const sat = new Date(now.getTime() + daysUntilSat * 86_400_000);
    return sat.toISOString().slice(0, 10);
}

export function createStockedDrop(options: StockedDropOptions = {}): StockedDrop {
    seedProducts();

    const name = options.name ?? 'Demo drop';
    const boxes = options.boxes ?? 5;
    const mince = options.mince ?? 10;
    const opensOffset = options.opensAtOffsetSeconds ?? -3600;
    const closesOffset = options.closesAtOffsetSeconds ?? null;
    const published = options.published ?? true;
    const announced = options.announced ?? false;
    const earlyAccessToken = options.earlyAccessToken ?? null;
    const deliveryDay = nextSaturdayIso();
    const deliveryDaysJson = JSON.stringify([deliveryDay]);

    const closesExpr = closesOffset === null ? 'NULL' : `NOW() + INTERVAL '${closesOffset} seconds'`;
    const publishedExpr = published ? 'NOW()' : 'NULL';
    const announcedExpr = announced ? 'NOW()' : 'NULL';
    const tokenExpr = earlyAccessToken === null ? 'NULL' : sqlLiteral(earlyAccessToken);

    const dropRow = queryOne<{ id: number }>(`
        INSERT INTO drops (name, opens_at, closes_at, published_at, announced_at, early_access_token, delivery_days, created_at, updated_at)
        VALUES (
            ${sqlLiteral(name)},
            NOW() + INTERVAL '${opensOffset} seconds',
            ${closesExpr},
            ${publishedExpr},
            ${announcedExpr},
            ${tokenExpr},
            ${sqlLiteral(deliveryDaysJson)}::jsonb,
            NOW(),
            NOW()
        )
        RETURNING id
    `);
    if (!dropRow) {
        throw new Error('Failed to insert stocked drop');
    }
    const dropId = dropRow.id;

    const products = queryAll<{ id: number; slug: string }>(`
        SELECT id, slug FROM products WHERE slug IN ('beef-box-5kg', 'beef-box-10kg', 'beef-mince-500g', 'beef-mince-5kg', 'delivery-fee')
    `);
    const bySlug = new Map(products.map((p) => [p.slug, p.id]));

    const insertItem = (
        slug: string,
        price: number,
        stripePriceId: string,
        qty: number | null,
        maxPerOrder: number,
    ): number => {
        const productId = bySlug.get(slug);
        if (!productId) {
            throw new Error(`Missing product ${slug}`);
        }
        const q = qty === null ? 'NULL' : String(qty);
        const row = queryOne<{ id: number }>(`
            INSERT INTO drop_items (drop_id, product_id, price, stripe_price_id, quantity, available, max_per_order, created_at, updated_at)
            VALUES (${dropId}, ${productId}, ${price}, ${sqlLiteral(stripePriceId)}, ${q}, ${q}, ${maxPerOrder}, NOW(), NOW())
            RETURNING id
        `);
        if (!row) {
            throw new Error(`Failed to insert drop item ${slug}`);
        }
        return row.id;
    };

    const boxId = insertItem('beef-box-5kg', 16000, 'price_e2e_5kg', boxes, 1);
    const largeBoxId = insertItem('beef-box-10kg', 27500, 'price_e2e_10kg', null, 1);
    const minceId = insertItem('beef-mince-500g', 1200, 'price_e2e_mince', mince, 10);
    const deliveryId = insertItem('delivery-fee', 1500, 'price_e2e_delivery', null, 1);
    const mincePackId = options.includeMincePack
        ? insertItem('beef-mince-5kg', 11000, 'price_e2e_mince_5kg', null, 5)
        : null;

    clearCache();

    return {
        dropId,
        boxId,
        largeBoxId,
        minceId,
        mincePackId,
        deliveryId,
        deliveryDays: [deliveryDay],
        earlyAccessToken,
    };
}

export function createAnnouncedDrop(
    opensAtOffsetSeconds: number,
    name = 'Next announced drop',
): {
    id: number;
    announcedLabel: string;
} {
    const row = queryOne<{ id: number; opens_at: string }>(`
        INSERT INTO drops (name, opens_at, published_at, announced_at, delivery_days, created_at, updated_at)
        VALUES (
            ${sqlLiteral(name)},
            NOW() + INTERVAL '${opensAtOffsetSeconds} seconds',
            NULL,
            NOW(),
            '[]'::jsonb,
            NOW(),
            NOW()
        )
        RETURNING id, opens_at
    `);
    if (!row) {
        throw new Error('Failed to insert announced drop');
    }
    clearCache();

    // Match Drop::announced_label() in Australia/Melbourne timezone: "%A %-d %B"
    const normalizedUtc = /(Z|[+-]\d{2}:?\d{2})$/.test(row.opens_at)
        ? row.opens_at
        : `${row.opens_at.replace(' ', 'T')}Z`;
    const opensDate = new Date(normalizedUtc);
    const melbourneParts = new Intl.DateTimeFormat('en-AU', {
        timeZone: 'Australia/Melbourne',
        weekday: 'long',
        day: 'numeric',
        month: 'long',
    }).formatToParts(opensDate);

    const weekday = melbourneParts.find((p) => p.type === 'weekday')?.value ?? '';
    const day = melbourneParts.find((p) => p.type === 'day')?.value ?? '';
    const month = melbourneParts.find((p) => p.type === 'month')?.value ?? '';

    return {
        id: row.id,
        announcedLabel: `${weekday} ${day} ${month}`,
    };
}

export function enrollAdminWithRecoveryCodes(email = ADMIN_EMAIL, password = ADMIN_PASSWORD): string[] {
    const out = runLaravel([
        'admin:enroll',
        `--email=${email}`,
        '--name=Dan Ferguson',
        `--password=${password}`,
        '--recovery-codes',
    ]);

    return out
        .split('\n')
        .map((line) => line.trim())
        .filter((line) => /^[A-Z0-9]{4}-[A-Z0-9]{4}$/.test(line));
}

export function createSubscriber(fields: { firstName?: string; phone: string; postcode?: string }): number {
    const firstName = fields.firstName ? sqlLiteral(fields.firstName) : 'NULL';
    const postcode = fields.postcode ? sqlLiteral(fields.postcode) : sqlLiteral('3350');
    const row = queryOne<{ id: number }>(`
        INSERT INTO subscribers (first_name, phone, postcode, consented_at, consent_source, consent_wording, created_at, updated_at)
        VALUES (${firstName}, ${sqlLiteral(fields.phone)}, ${postcode}, NOW(), 'web form', 'Yes, text me when beef boxes go on sale.', NOW(), NOW())
        RETURNING id
    `);
    if (!row) {
        throw new Error('Failed to create subscriber');
    }
    return row.id;
}

export function createSmsMessage(fields: {
    subscriberId?: number | null;
    contactPhone: string;
    broadcastId?: number | null;
    direction: 'inbound' | 'outbound';
    body: string;
    status?: string;
    readAt?: string | null;
    createdAtOffsetSeconds?: number;
}): number {
    const subId = fields.subscriberId ?? null;
    const bcId = fields.broadcastId ?? null;
    const to = fields.direction === 'inbound' ? '+61400000000' : fields.contactPhone;
    const from = fields.direction === 'inbound' ? fields.contactPhone : '+61400000000';
    const status = fields.status ?? (fields.direction === 'inbound' ? 'received' : 'sent');
    const readExpr = fields.readAt ? sqlLiteral(fields.readAt) : 'NULL';
    const createdExpr =
        fields.createdAtOffsetSeconds !== undefined
            ? `NOW() + INTERVAL '${fields.createdAtOffsetSeconds} seconds'`
            : 'NOW()';

    const row = queryOne<{ id: number }>(`
        INSERT INTO sms_messages (
            subscriber_id, contact_phone, sms_broadcast_id, direction, "to", "from", body, status,
            read_at, is_sign_up_confirmation, is_order_confirmation, created_at, updated_at
        )
        VALUES (
            ${subId === null ? 'NULL' : subId},
            ${sqlLiteral(fields.contactPhone)},
            ${bcId === null ? 'NULL' : bcId},
            ${sqlLiteral(fields.direction)},
            ${sqlLiteral(to)},
            ${sqlLiteral(from)},
            ${sqlLiteral(fields.body)},
            ${sqlLiteral(status)},
            ${readExpr},
            false,
            false,
            ${createdExpr},
            NOW()
        )
        RETURNING id
    `);
    if (!row) {
        throw new Error('Failed to create sms_message');
    }
    return row.id;
}

export function createSmsBroadcast(fields: { body: string; sent?: boolean }): number {
    const finishedExpr = fields.sent ? 'NOW()' : 'NULL';
    const startedExpr = fields.sent ? 'NOW()' : 'NULL';
    const row = queryOne<{ id: number }>(`
        INSERT INTO sms_broadcasts (body, audience, started_at, finished_at, created_at, updated_at)
        VALUES (${sqlLiteral(fields.body)}, '{"postcodes": []}'::jsonb, ${startedExpr}, ${finishedExpr}, NOW(), NOW())
        RETURNING id
    `);
    if (!row) {
        throw new Error('Failed to create sms_broadcast');
    }
    return row.id;
}

export function createPaidOrder(dropId: number, dropItemId: number, productId: number): number {
    const publicId = `01J9E2E${Date.now().toString().slice(-6)}0000000000000`.slice(0, 26);
    const row = queryOne<{ id: number }>(`
        INSERT INTO orders (
            public_id, drop_id, status, payment_method, delivery_method, customer_name, email, phone, total,
            paid_at, created_at, updated_at
        )
        VALUES (
            ${sqlLiteral(publicId)},
            ${dropId},
            'paid',
            'stripe',
            'pickup',
            'Jane Doe',
            'jane@example.com',
            '+61412345678',
            16000,
            NOW(),
            NOW(),
            NOW()
        )
        RETURNING id
    `);
    if (!row) {
        throw new Error('Failed to create order');
    }
    execSql(`
        INSERT INTO order_items (order_id, drop_item_id, product_id, quantity, unit_price, free, stock_units, created_at, updated_at)
        VALUES (${row.id}, ${dropItemId}, ${productId}, 1, 16000, false, 1, NOW(), NOW());
    `);
    return row.id;
}
