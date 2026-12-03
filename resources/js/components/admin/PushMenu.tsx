import { useEffect, useState } from 'react';
import { usePage } from '@inertiajs/react';
import { Bell, BellOff, Send } from 'lucide-react';
import {
    detectPushState,
    sendTestPush,
    turnOffPush,
    turnOnPush,
    type PushState,
    type TestPushResult,
} from '@/admin-push';
import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import type { SharedAdminProps } from '@/types/admin';

interface PushMenuProps {
    onTestResult?: (result: TestPushResult) => void;
}

export function PushMenu({ onTestResult }: PushMenuProps) {
    const { webPushPublicKey, csrfToken } = usePage<SharedAdminProps>().props;
    const [state, setState] = useState<PushState>('checking');

    useEffect(() => {
        if (!webPushPublicKey) {
            return;
        }
        let active = true;
        void detectPushState(csrfToken).then((next) => {
            if (active) {
                setState(next);
            }
        });
        return () => {
            active = false;
        };
    }, [webPushPublicKey, csrfToken]);

    async function handleTurnOn() {
        if (!webPushPublicKey) {
            return;
        }
        setState('busy');
        const next = await turnOnPush(webPushPublicKey, csrfToken);
        setState(next);
    }

    async function handleTurnOff() {
        setState('busy');
        const next = await turnOffPush(csrfToken);
        setState(next);
    }

    async function handleSendTest() {
        const result = await sendTestPush(csrfToken);
        onTestResult?.(result);
    }

    return (
        <DropdownMenu>
            <DropdownMenuTrigger asChild>
                <Button variant="outline" size="sm">
                    <Bell className="size-4" />
                    Notifications
                </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-72 p-2">
                <p className="px-2 py-2 text-sm text-muted-foreground">
                    {!webPushPublicKey &&
                        'Notifications for new texts aren’t set up yet: the site needs VAPID_PUBLIC_KEY and VAPID_PRIVATE_KEY.'}
                    {webPushPublicKey && (state === 'checking' || state === 'busy') && 'One moment…'}
                    {webPushPublicKey &&
                        state === 'unsupported' &&
                        'To get a notification for each new text, open this page in Safari on your iPhone, tap Share, then Add to Home Screen, and use Ferguson Livestock from your home screen.'}
                    {webPushPublicKey &&
                        state === 'denied' &&
                        'Notifications are blocked on this phone. Turn them on in Settings → Notifications → Ferguson Livestock.'}
                    {webPushPublicKey && state === 'off' && 'This phone doesn’t get notifications for new texts.'}
                    {webPushPublicKey && state === 'on' && 'This phone gets a notification for each new text.'}
                    {webPushPublicKey && state === 'failed' && 'That didn’t work. Try again in a moment.'}
                </p>

                {webPushPublicKey && (state === 'off' || state === 'failed' || state === 'on') && (
                    <>
                        <DropdownMenuSeparator />
                        {(state === 'off' || state === 'failed') && (
                            <DropdownMenuItem onSelect={() => void handleTurnOn()}>
                                <Bell className="size-4" />
                                Turn on notifications
                            </DropdownMenuItem>
                        )}
                        {state === 'on' && (
                            <>
                                <DropdownMenuItem onSelect={() => void handleSendTest()}>
                                    <Send className="size-4" />
                                    Send a test
                                </DropdownMenuItem>
                                <DropdownMenuItem onSelect={() => void handleTurnOff()}>
                                    <BellOff className="size-4" />
                                    Turn off
                                </DropdownMenuItem>
                            </>
                        )}
                    </>
                )}
            </DropdownMenuContent>
        </DropdownMenu>
    );
}
