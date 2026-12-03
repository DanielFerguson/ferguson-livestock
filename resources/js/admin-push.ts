/**
 * The admin as an app on the owner's phone. Registers the service worker that shows pushes, keeps the app icon's
 * badge in step with the conversations that need a look, and manages WebPush subscriptions against Laravel endpoints.
 */

export type PushState = 'checking' | 'busy' | 'unsupported' | 'denied' | 'off' | 'on' | 'failed';

export interface TestPushResult {
    status: 'sent' | 'no_subscriptions' | 'failed';
    title: string;
    body: string;
}

let workerPromise: Promise<ServiceWorkerRegistration> | null = null;

export function getServiceWorker(): Promise<ServiceWorkerRegistration> {
    if (typeof navigator === 'undefined' || !('serviceWorker' in navigator)) {
        return Promise.reject(new Error('This browser has no service workers.'));
    }

    if (workerPromise === null) {
        workerPromise = navigator.serviceWorker
            .register('/admin-sw.js', { scope: '/admin' })
            .then(() => navigator.serviceWorker.ready);
        workerPromise.catch(() => {});
    }

    return workerPromise;
}

export function setAppBadge(count: number): void {
    if (typeof navigator === 'undefined' || !('setAppBadge' in navigator)) {
        return;
    }

    const nav = navigator as Navigator & {
        setAppBadge: (count?: number) => Promise<void>;
        clearAppBadge: () => Promise<void>;
    };

    const op = count > 0 ? nav.setAppBadge(count) : nav.clearAppBadge();
    op.catch(() => {});
}

export function supportsPush(): boolean {
    return (
        typeof window !== 'undefined' &&
        typeof navigator !== 'undefined' &&
        'serviceWorker' in navigator &&
        'PushManager' in window &&
        'Notification' in window
    );
}

function keyBytes(base64url: string): ArrayBuffer {
    const base64 = (base64url + '='.repeat((4 - (base64url.length % 4)) % 4)).replace(/-/g, '+').replace(/_/g, '/');
    const decoded = atob(base64);
    const bytes = new Uint8Array(decoded.length);
    for (let i = 0; i < decoded.length; i++) {
        bytes[i] = decoded.charCodeAt(i);
    }
    return bytes.buffer;
}

function describeSubscription(subscription: PushSubscription) {
    const pushManagerWithEncodings = PushManager as typeof PushManager & {
        supportedContentEncodings?: string[];
    };
    const encodings = pushManagerWithEncodings.supportedContentEncodings ?? ['aes128gcm'];
    const json = subscription.toJSON();

    return {
        endpoint: json.endpoint ?? subscription.endpoint,
        keys: json.keys ?? {},
        contentEncoding: encodings.includes('aes128gcm') ? 'aes128gcm' : encodings[0],
    };
}

export async function savePushSubscription(subscription: PushSubscription, csrfToken: string): Promise<boolean> {
    const response = await fetch('/admin/push-subscriptions', {
        method: 'POST',
        headers: {
            'Content-Type': 'application/json',
            Accept: 'application/json',
            'X-CSRF-TOKEN': csrfToken,
        },
        body: JSON.stringify(describeSubscription(subscription)),
    });

    if (!response.ok) {
        return false;
    }

    const payload = (await response.json()) as { saved?: boolean };
    if (payload.saved === true) {
        window.dispatchEvent(new CustomEvent('push-subscribed'));
        return true;
    }

    return false;
}

export async function removePushSubscription(endpoint: string, csrfToken: string): Promise<void> {
    await fetch('/admin/push-subscriptions', {
        method: 'DELETE',
        headers: {
            'Content-Type': 'application/json',
            Accept: 'application/json',
            'X-CSRF-TOKEN': csrfToken,
        },
        body: JSON.stringify({ endpoint }),
    });
}

export async function detectPushState(csrfToken: string): Promise<PushState> {
    if (!supportsPush()) {
        return 'unsupported';
    }

    if (Notification.permission === 'denied') {
        return 'denied';
    }

    let subscription: PushSubscription | null;
    try {
        const reg = await getServiceWorker();
        subscription = await reg.pushManager.getSubscription();
    } catch {
        return 'unsupported';
    }

    if (subscription === null) {
        return 'off';
    }

    try {
        const ok = await savePushSubscription(subscription, csrfToken);
        return ok ? 'on' : 'failed';
    } catch {
        return 'failed';
    }
}

export async function turnOnPush(publicKey: string, csrfToken: string): Promise<PushState> {
    const permission = await Notification.requestPermission();
    if (permission !== 'granted') {
        return permission === 'denied' ? 'denied' : 'off';
    }

    let subscription: PushSubscription;
    try {
        const reg = await getServiceWorker();
        subscription = await reg.pushManager.subscribe({
            userVisibleOnly: true,
            applicationServerKey: keyBytes(publicKey),
        });
    } catch {
        return 'failed';
    }

    try {
        const ok = await savePushSubscription(subscription, csrfToken);
        return ok ? 'on' : 'failed';
    } catch {
        return 'failed';
    }
}

export async function turnOffPush(csrfToken: string): Promise<PushState> {
    try {
        const reg = await getServiceWorker();
        const subscription = await reg.pushManager.getSubscription();
        if (subscription !== null) {
            await removePushSubscription(subscription.endpoint, csrfToken);
            await subscription.unsubscribe();
        }
        return 'off';
    } catch {
        return 'failed';
    }
}

export async function sendTestPush(csrfToken: string): Promise<TestPushResult> {
    const response = await fetch('/admin/push-subscriptions/test', {
        method: 'POST',
        headers: {
            'Content-Type': 'application/json',
            Accept: 'application/json',
            'X-CSRF-TOKEN': csrfToken,
        },
        body: JSON.stringify({}),
    });

    if (!response.ok) {
        return {
            status: 'failed',
            title: 'Test failed',
            body: 'Could not send test push right now.',
        };
    }

    return (await response.json()) as TestPushResult;
}
