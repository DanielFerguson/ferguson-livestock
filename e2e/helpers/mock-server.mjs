import http from 'node:http';

const PORT = Number(process.env.E2E_MOCK_PORT || 4199);

let mode = 'pay';
let sessionCounter = 0;
let smsCounter = 0;
const sessions = new Map();
const sentSms = [];

function readBody(req) {
    return new Promise((resolve, reject) => {
        const chunks = [];
        req.on('data', (chunk) => chunks.push(chunk));
        req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
        req.on('error', reject);
    });
}

function sendJson(res, status, data) {
    const body = JSON.stringify(data);
    res.writeHead(status, {
        'Content-Type': 'application/json',
        'Content-Length': Buffer.byteLength(body),
    });
    res.end(body);
}

const server = http.createServer(async (req, res) => {
    const url = new URL(req.url || '/', `http://127.0.0.1:${PORT}`);
    const pathname = url.pathname;
    const method = req.method || 'GET';

    if (pathname === '/__health') {
        return sendJson(res, 200, { ok: true });
    }

    if (pathname === '/__control/reset' && method === 'POST') {
        mode = 'pay';
        sessionCounter = 0;
        smsCounter = 0;
        sessions.clear();
        sentSms.length = 0;
        return sendJson(res, 200, { ok: true });
    }

    if (pathname === '/__control/mode' && method === 'POST') {
        const raw = await readBody(req);
        const parsed = raw ? JSON.parse(raw) : {};
        mode = parsed.mode === 'cancel' ? 'cancel' : 'pay';
        return sendJson(res, 200, { mode });
    }

    if (pathname === '/__control/sms' && method === 'GET') {
        return sendJson(res, 200, { sent: sentSms });
    }

    // Stripe: Create Checkout Session
    if (pathname === '/v1/checkout/sessions' && method === 'POST') {
        const raw = await readBody(req);
        const params = new URLSearchParams(raw);
        sessionCounter += 1;
        const id = `cs_test_e2e_${sessionCounter}`;
        const session = {
            id,
            status: 'open',
            payment_status: 'unpaid',
            url: `http://localhost:${PORT}/checkout/pay/${id}`,
            success_url:
                params.get('success_url') || 'http://localhost:4100/order-confirmed?session_id={CHECKOUT_SESSION_ID}',
            cancel_url:
                params.get('cancel_url') || 'http://localhost:4100/checkout/cancel?session_id={CHECKOUT_SESSION_ID}',
            metadata: {
                order_id: params.get('metadata[order_id]') || params.get('client_reference_id') || '',
            },
            payment_intent: null,
            customer_details: null,
            shipping_details: null,
        };
        sessions.set(id, session);
        return sendJson(res, 200, session);
    }

    // Stripe: Retrieve Checkout Session
    const retrieveMatch = pathname.match(/^\/v1\/checkout\/sessions\/([^/]+)$/);
    if (retrieveMatch && method === 'GET') {
        const id = decodeURIComponent(retrieveMatch[1]);
        const session = sessions.get(id);
        if (!session) {
            return sendJson(res, 404, { error: { code: 'resource_missing', message: 'No such session' } });
        }
        return sendJson(res, 200, session);
    }

    // Stripe: Expire Checkout Session
    const expireMatch = pathname.match(/^\/v1\/checkout\/sessions\/([^/]+)\/expire$/);
    if (expireMatch && method === 'POST') {
        const id = decodeURIComponent(expireMatch[1]);
        const session = sessions.get(id);
        if (!session) {
            return sendJson(res, 404, { error: { code: 'resource_missing', message: 'No such session' } });
        }
        session.status = 'expired';
        session.payment_status = 'unpaid';
        return sendJson(res, 200, session);
    }

    // Stripe: List active prices
    if (pathname === '/v1/prices' && method === 'GET') {
        return sendJson(res, 200, {
            object: 'list',
            has_more: false,
            data: [
                {
                    id: 'price_e2e_5kg',
                    active: true,
                    type: 'one_time',
                    currency: 'aud',
                    unit_amount: 16000,
                    product: { id: 'prod_5kg', name: '5kg Beef Box' },
                },
                {
                    id: 'price_e2e_10kg',
                    active: true,
                    type: 'one_time',
                    currency: 'aud',
                    unit_amount: 27500,
                    product: { id: 'prod_10kg', name: '10kg Beef Box' },
                },
            ],
        });
    }

    // Stripe: Retrieve price
    const priceMatch = pathname.match(/^\/v1\/prices\/([^/]+)$/);
    if (priceMatch && method === 'GET') {
        const id = decodeURIComponent(priceMatch[1]);
        return sendJson(res, 200, {
            id,
            object: 'price',
            active: true,
            type: 'one_time',
            currency: 'aud',
            unit_amount: 16000,
            product: { id: 'prod_mock', name: 'Mock Product' },
        });
    }

    // Stripe: Webhook endpoints
    if (pathname === '/v1/webhook_endpoints' && method === 'GET') {
        return sendJson(res, 200, {
            object: 'list',
            has_more: false,
            data: [
                {
                    id: 'we_e2e_1',
                    status: 'enabled',
                    url: 'http://localhost:4100/api/webhooks/stripe',
                    enabled_events: [
                        'checkout.session.completed',
                        'checkout.session.expired',
                        'checkout.session.async_payment_succeeded',
                        'checkout.session.async_payment_failed',
                        'charge.refunded',
                    ],
                },
            ],
        });
    }

    // Stripe: Refunds
    if (pathname === '/v1/refunds' && method === 'POST') {
        return sendJson(res, 200, { id: 're_e2e_1', status: 'succeeded' });
    }

    // Browser redirect simulating Stripe Checkout hosted page
    const payMatch = pathname.match(/^\/checkout\/pay\/([^/]+)$/);
    if (payMatch && method === 'GET') {
        const id = decodeURIComponent(payMatch[1]);
        const session = sessions.get(id);
        if (!session) {
            res.writeHead(404);
            res.end('Unknown checkout session');
            return;
        }

        if (mode === 'cancel') {
            const target = session.cancel_url.replace('{CHECKOUT_SESSION_ID}', encodeURIComponent(id));
            res.writeHead(302, { Location: target });
            res.end();
            return;
        }

        session.status = 'complete';
        session.payment_status = 'paid';
        session.payment_intent = `pi_e2e_${sessionCounter}`;
        session.customer_details = {
            name: 'Jane Doe',
            email: 'jane@example.com',
            phone: '+61412345678',
        };
        session.shipping_details = {
            address: {
                line1: '12 Sturt St',
                line2: null,
                city: 'Ballarat',
                state: 'VIC',
                postal_code: '3350',
                country: 'AU',
            },
        };

        const target = session.success_url.replace('{CHECKOUT_SESSION_ID}', encodeURIComponent(id));
        res.writeHead(302, { Location: target });
        res.end();
        return;
    }

    // Twilio: Send SMS
    if (/^\/2010-04-01\/Accounts\/[^/]+\/Messages\.json$/.test(pathname) && method === 'POST') {
        const raw = await readBody(req);
        const params = new URLSearchParams(raw);
        smsCounter += 1;
        const sid = `SM_e2e_${smsCounter}`;
        sentSms.push({
            to: params.get('To') || '',
            from: params.get('From') || '',
            body: params.get('Body') || '',
            sid,
        });
        return sendJson(res, 201, { sid, num_segments: '1', status: 'queued' });
    }

    sendJson(res, 404, { error: 'Not found' });
});

server.listen(PORT, '127.0.0.1', () => {
    process.stdout.write(`E2E mock server listening on http://127.0.0.1:${PORT}\n`);
});
