import { useEffect, useState } from 'react';
import { Link, usePage } from '@inertiajs/react';
import { Alert } from '@/components/ui/alert';
import type { SharedAdminProps } from '@/types/admin';

export function PushWarningBanner() {
    const { pushIsSetUp, hasPushSubscription } = usePage<SharedAdminProps>().props;
    const [dismissed, setDismissed] = useState(false);

    useEffect(() => {
        const handler = () => setDismissed(true);
        window.addEventListener('push-subscribed', handler);
        return () => window.removeEventListener('push-subscribed', handler);
    }, []);

    if (!pushIsSetUp || hasPushSubscription || dismissed) {
        return null;
    }

    return (
        <Alert variant="warning" className="mb-6">
            No phone gets a notification for new texts, so check{' '}
            <Link href="/admin/conversations" className="font-semibold underline">
                Conversations
            </Link>{' '}
            yourself. To turn them on, open Ferguson Livestock from your phone’s home screen (if it isn’t there, add it
            from Safari: Share, then Add to Home Screen) and tap Turn on notifications in Conversations.
        </Alert>
    );
}
