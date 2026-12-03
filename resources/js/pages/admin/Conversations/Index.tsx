import { useEffect, useRef, useState, type FormEvent } from 'react';
import { router, useForm, usePoll } from '@inertiajs/react';
import { Check, Flag, FlagOff, Send } from 'lucide-react';
import type { TestPushResult } from '@/admin-push';
import { PushMenu } from '@/components/admin/PushMenu';
import { Alert } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Input, Select, Textarea } from '@/components/ui/input';
import { AdminLayout } from '@/layouts/AdminLayout';
import { cn } from '@/lib/utils';

interface ConversationListItem {
    phone: string;
    phoneFormatted: string;
    name: string | null;
    lastBody: string;
    lastDirection: string;
    lastAt: string;
    unread: number;
    optedOut: boolean;
    followUp: boolean;
    needsReply: boolean;
    attention: boolean;
}

interface ThreadMessageItem {
    id: number;
    direction: string;
    body: string;
    status: string;
    statusLabel: string;
    createdAt: string;
    isBroadcast: boolean;
    optedOutInMessage: boolean;
}

interface FilterOptionItem {
    value: string;
    label: string;
    count: number;
}

interface ConversationsProps {
    conversations: ConversationListItem[];
    filterOptions: FilterOptionItem[];
    activeFilter: string;
    search: string;
    selectedPhone: string | null;
    selectedPhoneFormatted: string | null;
    thread: ThreadMessageItem[];
    standing: {
        followUp: boolean;
        needsReply: boolean;
        attention: boolean;
    } | null;
    subscriber: {
        id: number;
        firstName: string | null;
        phone: string;
        phoneFormatted: string;
    } | null;
    optedOut: boolean;
}

export default function ConversationsIndex({
    conversations,
    filterOptions,
    activeFilter,
    search: initialSearch,
    selectedPhone,
    selectedPhoneFormatted,
    thread,
    standing,
    subscriber,
    optedOut,
}: ConversationsProps) {
    usePoll(5000);

    const [search, setSearch] = useState(initialSearch);
    const [pushTestResult, setPushTestResult] = useState<TestPushResult | null>(null);
    const messagesEndRef = useRef<HTMLDivElement | null>(null);

    const replyForm = useForm({
        phone: selectedPhone ?? '',
        body: '',
    });

    useEffect(() => {
        replyForm.setData('phone', selectedPhone ?? '');
    }, [selectedPhone, replyForm.setData]);

    useEffect(() => {
        messagesEndRef.current?.scrollIntoView({ behavior: 'smooth' });
    }, [selectedPhone, thread.length]);

    function navigateParams(params: { phone?: string | null; filter?: string; search?: string }) {
        const nextPhone = params.phone !== undefined ? params.phone : selectedPhone;
        const nextFilter = params.filter !== undefined ? params.filter : activeFilter;
        const nextSearch = params.search !== undefined ? params.search : search;

        router.get(
            '/admin/conversations',
            {
                phone: nextPhone || undefined,
                filter: nextFilter !== 'all' ? nextFilter : undefined,
                search: nextSearch || undefined,
            },
            { preserveState: true, replace: true },
        );
    }

    function submitSearch(event: FormEvent) {
        event.preventDefault();
        navigateParams({ search });
    }

    function submitReply(event: FormEvent) {
        event.preventDefault();
        if (!selectedPhone || replyForm.data.body.trim() === '') return;

        replyForm.post('/admin/conversations/reply', {
            preserveScroll: true,
            onSuccess: () => replyForm.setData('body', ''),
        });
    }

    const draftLen = replyForm.data.body.length;
    const segments = draftLen === 0 ? 0 : Math.ceil(draftLen / 160);

    return (
        <AdminLayout
            title="Conversations"
            subtitle="Replies to your texts and inbound questions."
            actions={<PushMenu onTestResult={setPushTestResult} />}
        >
            {pushTestResult && (
                <Alert
                    variant={
                        pushTestResult.status === 'sent'
                            ? 'success'
                            : pushTestResult.status === 'no_subscriptions'
                              ? 'warning'
                              : 'destructive'
                    }
                    className="mb-4"
                >
                    <p className="font-semibold">{pushTestResult.title}</p>
                    <p className="text-xs opacity-90">{pushTestResult.body}</p>
                </Alert>
            )}

            <div className="grid items-start gap-4 md:grid-cols-[20rem_minmax(0,1fr)]">
                {/* Left conversation list */}
                <div className="overflow-hidden rounded-xl border border-border bg-card">
                    <form onSubmit={submitSearch} className="flex gap-2 border-b border-border p-3">
                        <Input
                            type="search"
                            placeholder="Search"
                            value={search}
                            onChange={(e) => {
                                setSearch(e.target.value);
                                navigateParams({ search: e.target.value });
                            }}
                            className="min-w-0 flex-1"
                        />
                        <Select
                            value={activeFilter}
                            onChange={(e) => navigateParams({ filter: e.target.value })}
                            className="w-36 shrink-0"
                            aria-label="Show"
                        >
                            {filterOptions.map((opt) => (
                                <option key={opt.value} value={opt.value}>
                                    {opt.label} ({opt.count})
                                </option>
                            ))}
                        </Select>
                    </form>

                    <div className="max-h-[65vh] divide-y divide-border/70 overflow-y-auto">
                        {conversations.length === 0 ? (
                            <p className="px-4 py-6 text-sm text-muted-foreground">
                                {search === '' && activeFilter === 'all'
                                    ? 'Nobody has texted yet. Replies to your broadcasts show up here.'
                                    : 'No conversations match that.'}
                            </p>
                        ) : (
                            conversations.map((conv) => {
                                const isOpen = conv.phone === selectedPhone;
                                return (
                                    <button
                                        key={conv.phone}
                                        type="button"
                                        onClick={() => navigateParams({ phone: conv.phone })}
                                        className={cn(
                                            'block w-full px-4 py-3 text-left transition-colors hover:bg-muted/60 cursor-pointer',
                                            isOpen && 'bg-accent/70',
                                        )}
                                    >
                                        <div className="flex items-center justify-between gap-2 font-semibold text-sm">
                                            <span className="truncate">{conv.name ?? conv.phoneFormatted}</span>
                                            {conv.unread > 0 ? (
                                                <span className="inline-flex min-w-5 items-center justify-center rounded-full bg-amber-600 px-1.5 text-xs font-semibold leading-5 text-white">
                                                    {conv.unread}
                                                </span>
                                            ) : conv.followUp ? (
                                                <span className="shrink-0 text-xs font-normal text-amber-700 dark:text-amber-300">
                                                    Come back to
                                                </span>
                                            ) : conv.needsReply ? (
                                                <span className="shrink-0 text-xs font-normal text-amber-700 dark:text-amber-300">
                                                    Needs reply
                                                </span>
                                            ) : conv.optedOut ? (
                                                <Badge variant="gray" className="px-2 py-0 text-[11px]">
                                                    Opted out
                                                </Badge>
                                            ) : null}
                                        </div>
                                        <p className="mt-0.5 truncate text-xs text-muted-foreground">
                                            {conv.lastDirection === 'outbound' ? 'You: ' : ''}
                                            {conv.lastBody}
                                        </p>
                                    </button>
                                );
                            })
                        )}
                    </div>
                </div>

                {/* Right thread pane */}
                <div className="overflow-hidden rounded-xl border border-border bg-card">
                    {!selectedPhone ? (
                        <p className="p-6 text-sm text-muted-foreground">
                            Choose a conversation to read it and answer.
                        </p>
                    ) : (
                        <>
                            <div className="flex flex-wrap items-start justify-between gap-3 border-b border-border px-4 py-3.5">
                                <div>
                                    <div className="flex items-center gap-2 font-semibold">
                                        <span>{subscriber?.firstName ?? selectedPhoneFormatted ?? selectedPhone}</span>
                                        {optedOut && <Badge variant="gray">Opted out</Badge>}
                                    </div>
                                    {subscriber?.firstName && (
                                        <p className="text-xs text-muted-foreground">
                                            {selectedPhoneFormatted ?? selectedPhone}
                                        </p>
                                    )}
                                </div>

                                <div className="flex flex-wrap items-center gap-2">
                                    {standing?.followUp ? (
                                        <Button
                                            variant="outline"
                                            size="sm"
                                            onClick={() =>
                                                router.post(
                                                    '/admin/conversations/clear-follow-up',
                                                    { phone: selectedPhone },
                                                    { preserveScroll: true },
                                                )
                                            }
                                        >
                                            <FlagOff className="size-3.5" />
                                            Clear flag
                                        </Button>
                                    ) : (
                                        <Button
                                            variant="outline"
                                            size="sm"
                                            onClick={() =>
                                                router.post(
                                                    '/admin/conversations/follow-up',
                                                    { phone: selectedPhone },
                                                    { preserveScroll: true },
                                                )
                                            }
                                        >
                                            <Flag className="size-3.5" />
                                            Come back to
                                        </Button>
                                    )}
                                    {standing?.attention && (
                                        <Button
                                            size="sm"
                                            onClick={() =>
                                                router.post(
                                                    '/admin/conversations/done',
                                                    { phone: selectedPhone },
                                                    { preserveScroll: true },
                                                )
                                            }
                                        >
                                            <Check className="size-3.5" />
                                            Done
                                        </Button>
                                    )}
                                </div>
                            </div>

                            <div className="flex max-h-[55vh] min-h-40 flex-col gap-2.5 overflow-y-auto p-4">
                                {thread.map((msg) => {
                                    const inbound = msg.direction === 'inbound';
                                    return (
                                        <div
                                            key={msg.id}
                                            className={cn(
                                                'max-w-[80%] rounded-xl px-3.5 py-2 text-sm',
                                                inbound
                                                    ? 'self-start bg-muted text-foreground'
                                                    : 'self-end bg-primary/15 text-foreground',
                                            )}
                                        >
                                            <p className="whitespace-pre-wrap break-words">{msg.body}</p>
                                            <p className="mt-1 text-[11px] text-muted-foreground">
                                                {msg.createdAt}
                                                {msg.isBroadcast ? ' · Broadcast' : ''}
                                                {!inbound ? ` · ${msg.statusLabel}` : ''}
                                            </p>
                                            {msg.optedOutInMessage && (
                                                <p className="mt-1 text-xs text-amber-700 dark:text-amber-300">
                                                    Asked to stop, so they were opted out.
                                                </p>
                                            )}
                                        </div>
                                    );
                                })}
                                <div ref={messagesEndRef} />
                            </div>

                            <div className="border-t border-border p-4">
                                {optedOut ? (
                                    <p className="text-sm text-muted-foreground">
                                        They’ve opted out of texts, so you can’t text them.
                                    </p>
                                ) : (
                                    <form onSubmit={submitReply} className="space-y-2.5">
                                        <Textarea
                                            rows={3}
                                            maxLength={640}
                                            placeholder="Write an answer. It goes from the shop’s number."
                                            value={replyForm.data.body}
                                            onChange={(e) => replyForm.setData('body', e.target.value)}
                                        />
                                        {replyForm.errors.body && (
                                            <p className="text-xs text-destructive">{replyForm.errors.body}</p>
                                        )}
                                        <div className="flex items-center justify-between gap-3">
                                            <span className="text-xs text-muted-foreground">
                                                {draftLen > 0
                                                    ? `${draftLen}/640 characters · ${segments} ${segments === 1 ? 'text' : 'texts'}`
                                                    : 'Max 640 characters'}
                                            </span>
                                            <Button
                                                type="submit"
                                                size="sm"
                                                disabled={replyForm.processing || replyForm.data.body.trim() === ''}
                                            >
                                                <Send className="size-3.5" />
                                                {replyForm.processing ? 'Sending…' : 'Send'}
                                            </Button>
                                        </div>
                                    </form>
                                )}
                            </div>
                        </>
                    )}
                </div>
            </div>
        </AdminLayout>
    );
}
