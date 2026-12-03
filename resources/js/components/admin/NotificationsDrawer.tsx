import { useCallback, useEffect, useState } from 'react';
import { Link, usePage } from '@inertiajs/react';
import { Bell, Check, CheckCheck } from 'lucide-react';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle,
    DialogTrigger,
} from '@/components/ui/dialog';
import { cn } from '@/lib/utils';
import type { AdminNotification, SharedAdminProps } from '@/types/admin';

export function NotificationsDrawer() {
    const { notificationsCount, csrfToken } = usePage<SharedAdminProps>().props;
    const [open, setOpen] = useState(false);
    const [loading, setLoading] = useState(false);
    const [items, setItems] = useState<AdminNotification[]>([]);
    const [unreadCount, setUnreadCount] = useState<number>(notificationsCount ?? 0);

    useEffect(() => {
        if (typeof notificationsCount === 'number') {
            setUnreadCount(notificationsCount);
        }
    }, [notificationsCount]);

    const loadNotifications = useCallback(async () => {
        setLoading(true);
        try {
            const response = await fetch('/admin/notifications', {
                headers: { Accept: 'application/json' },
            });
            if (response.ok) {
                const payload = (await response.json()) as {
                    notifications: AdminNotification[];
                    unreadCount: number;
                };
                setItems(payload.notifications);
                setUnreadCount(payload.unreadCount);
            }
        } finally {
            setLoading(false);
        }
    }, []);

    useEffect(() => {
        if (open) {
            void loadNotifications();
        }
    }, [open, loadNotifications]);

    async function markRead(id: string) {
        const response = await fetch(`/admin/notifications/${id}/read`, {
            method: 'POST',
            headers: {
                Accept: 'application/json',
                'X-CSRF-TOKEN': csrfToken,
            },
        });
        if (response.ok) {
            const payload = (await response.json()) as { unreadCount: number };
            setUnreadCount(payload.unreadCount);
            setItems((prev) => prev.map((item) => (item.id === id ? { ...item, readAt: 'Just now' } : item)));
        }
    }

    async function markAllRead() {
        const response = await fetch('/admin/notifications/read-all', {
            method: 'POST',
            headers: {
                Accept: 'application/json',
                'X-CSRF-TOKEN': csrfToken,
            },
        });
        if (response.ok) {
            setUnreadCount(0);
            setItems((prev) => prev.map((item) => ({ ...item, readAt: item.readAt ?? 'Just now' })));
        }
    }

    return (
        <Dialog open={open} onOpenChange={setOpen}>
            <DialogTrigger asChild>
                <Button variant="ghost" size="icon" className="relative" aria-label="Admin alerts">
                    <Bell className="size-4" />
                    {unreadCount > 0 && (
                        <span className="absolute -right-0.5 -top-0.5 inline-flex min-w-4 items-center justify-center rounded-full bg-amber-600 px-1 text-[10px] font-semibold leading-4 text-white">
                            {unreadCount > 99 ? '99+' : unreadCount}
                        </span>
                    )}
                </Button>
            </DialogTrigger>
            <DialogContent className="max-h-[85vh] max-w-lg overflow-hidden p-0">
                <DialogHeader className="border-b border-border px-6 py-4">
                    <div className="flex items-center justify-between pr-8">
                        <div>
                            <DialogTitle>Notifications</DialogTitle>
                            <DialogDescription>Pre-flight checks, job alerts, and system notices.</DialogDescription>
                        </div>
                        {unreadCount > 0 && (
                            <Button variant="outline" size="sm" onClick={() => void markAllRead()}>
                                <CheckCheck className="size-3.5" />
                                Mark all read
                            </Button>
                        )}
                    </div>
                </DialogHeader>

                <div className="max-h-[62vh] divide-y divide-border overflow-y-auto">
                    {loading && items.length === 0 ? (
                        <p className="p-6 text-sm text-muted-foreground">Loading notifications…</p>
                    ) : items.length === 0 ? (
                        <p className="p-6 text-sm text-muted-foreground">No notifications yet.</p>
                    ) : (
                        items.map((item) => (
                            <div
                                key={item.id}
                                className={cn('px-6 py-4 transition-colors', !item.readAt && 'bg-primary/5')}
                            >
                                <div className="flex items-start justify-between gap-3">
                                    <div className="space-y-1">
                                        <div className="flex items-center gap-2">
                                            {!item.readAt && (
                                                <span className="size-2 shrink-0 rounded-full bg-primary" />
                                            )}
                                            <p className="text-sm font-semibold">{item.title}</p>
                                        </div>
                                        {item.body && (
                                            <p className="whitespace-pre-wrap text-sm text-muted-foreground">
                                                {item.body}
                                            </p>
                                        )}
                                        <p className="text-xs text-muted-foreground">{item.createdAt}</p>
                                        {item.actions.length > 0 && (
                                            <div className="flex flex-wrap gap-2 pt-1">
                                                {item.actions.map((action) => (
                                                    <Link
                                                        key={action.name}
                                                        href={action.url}
                                                        onClick={() => setOpen(false)}
                                                        className="text-xs font-medium text-primary underline underline-offset-2"
                                                    >
                                                        {action.label}
                                                    </Link>
                                                ))}
                                            </div>
                                        )}
                                    </div>
                                    {!item.readAt && (
                                        <Button
                                            variant="ghost"
                                            size="sm"
                                            onClick={() => void markRead(item.id)}
                                            title="Mark read"
                                        >
                                            <Check className="size-4" />
                                        </Button>
                                    )}
                                </div>
                            </div>
                        ))
                    )}
                </div>
            </DialogContent>
        </Dialog>
    );
}
