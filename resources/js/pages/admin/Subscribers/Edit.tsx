import { useState, type FormEvent } from 'react';
import { Link, router, useForm } from '@inertiajs/react';
import { ArrowLeft, Ban, Send, Trash2 } from 'lucide-react';
import { ConfirmDialog } from '@/components/admin/ConfirmDialog';
import { StatusBadge } from '@/components/admin/StatusBadge';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { AdminLayout } from '@/layouts/AdminLayout';

interface SubscriberEditProps {
    subscriber: {
        id: number;
        firstName: string | null;
        phone: string;
        postcode: string | null;
        consentedAt: string;
        consentSource: string;
        consentWording: string;
        consentIp: string | null;
        unsubscribedAt: string | null;
        isSubscribed: boolean;
    };
    messages: {
        id: number;
        createdAt: string;
        direction: string;
        directionLabel: string;
        body: string;
        status: string;
        statusLabel: string;
        statusColor: string;
    }[];
}

export default function SubscribersEdit({ subscriber, messages }: SubscriberEditProps) {
    const form = useForm({
        first_name: subscriber.firstName ?? '',
        phone: subscriber.phone,
        postcode: subscriber.postcode ?? '',
    });

    const [optOutOpen, setOptOutOpen] = useState(false);
    const [deleteOpen, setDeleteOpen] = useState(false);

    function submit(event: FormEvent) {
        event.preventDefault();
        form.patch(`/admin/subscribers/${subscriber.id}`);
    }

    return (
        <AdminLayout
            title={subscriber.firstName ?? subscriber.phone}
            subtitle={subscriber.phone}
            actions={
                <div className="flex flex-wrap items-center gap-2">
                    <Button variant="outline" size="sm" asChild>
                        <Link href="/admin/subscribers">
                            <ArrowLeft className="size-4" />
                            Subscribers
                        </Link>
                    </Button>
                    {subscriber.isSubscribed && (
                        <>
                            <Button
                                variant="outline"
                                size="sm"
                                onClick={() => router.post(`/admin/subscribers/${subscriber.id}/confirmation`)}
                            >
                                <Send className="size-4" />
                                Send confirmation
                            </Button>
                            <Button variant="outline" size="sm" onClick={() => setOptOutOpen(true)}>
                                <Ban className="size-4" />
                                Opt out
                            </Button>
                        </>
                    )}
                    <Button variant="destructive" size="sm" onClick={() => setDeleteOpen(true)}>
                        <Trash2 className="size-4" />
                        Delete
                    </Button>
                </div>
            }
        >
            <div className="space-y-6">
                <form onSubmit={submit}>
                    <Card>
                        <CardHeader className="flex flex-row items-center justify-between">
                            <CardTitle>Subscriber details</CardTitle>
                            <Badge variant={subscriber.isSubscribed ? 'success' : 'gray'}>
                                {subscriber.isSubscribed ? 'Subscribed' : 'Opted out'}
                            </Badge>
                        </CardHeader>
                        <CardContent className="grid gap-4 sm:grid-cols-3">
                            <div className="space-y-1.5">
                                <Label htmlFor="first_name">First name</Label>
                                <Input
                                    id="first_name"
                                    value={form.data.first_name}
                                    onChange={(e) => form.setData('first_name', e.target.value)}
                                />
                                {form.errors.first_name && (
                                    <p className="text-xs text-destructive">{form.errors.first_name}</p>
                                )}
                            </div>
                            <div className="space-y-1.5">
                                <Label htmlFor="phone">Mobile</Label>
                                <Input
                                    id="phone"
                                    value={form.data.phone}
                                    onChange={(e) => form.setData('phone', e.target.value)}
                                    required
                                />
                                {form.errors.phone && <p className="text-xs text-destructive">{form.errors.phone}</p>}
                            </div>
                            <div className="space-y-1.5">
                                <Label htmlFor="postcode">Postcode</Label>
                                <Input
                                    id="postcode"
                                    maxLength={4}
                                    value={form.data.postcode}
                                    onChange={(e) => form.setData('postcode', e.target.value)}
                                />
                                {form.errors.postcode && (
                                    <p className="text-xs text-destructive">{form.errors.postcode}</p>
                                )}
                            </div>
                            <div className="sm:col-span-3">
                                <Button type="submit" disabled={form.processing}>
                                    {form.processing ? 'Saving…' : 'Save changes'}
                                </Button>
                            </div>
                        </CardContent>
                    </Card>
                </form>

                {/* Consent record */}
                <Card>
                    <CardHeader>
                        <CardTitle>Consent evidence</CardTitle>
                    </CardHeader>
                    <CardContent className="grid gap-4 text-sm sm:grid-cols-2">
                        <div>
                            <p className="text-xs text-muted-foreground">Consented</p>
                            <p>{subscriber.consentedAt}</p>
                        </div>
                        <div>
                            <p className="text-xs text-muted-foreground">Source</p>
                            <p>{subscriber.consentSource}</p>
                        </div>
                        <div>
                            <p className="text-xs text-muted-foreground">IP address</p>
                            <p className="font-mono text-xs">{subscriber.consentIp ?? '—'}</p>
                        </div>
                        <div>
                            <p className="text-xs text-muted-foreground">Unsubscribed</p>
                            <p>{subscriber.unsubscribedAt ?? '—'}</p>
                        </div>
                        <div className="sm:col-span-2">
                            <p className="text-xs text-muted-foreground">Wording</p>
                            <p className="text-muted-foreground">{subscriber.consentWording}</p>
                        </div>
                    </CardContent>
                </Card>

                {/* Message history */}
                <Card>
                    <CardHeader>
                        <CardTitle>Messages</CardTitle>
                    </CardHeader>
                    <CardContent className="p-0">
                        {messages.length === 0 ? (
                            <p className="p-8 text-center text-sm text-muted-foreground">
                                No texts sent or received yet.
                            </p>
                        ) : (
                            <Table>
                                <TableHeader>
                                    <TableRow>
                                        <TableHead>When</TableHead>
                                        <TableHead>Direction</TableHead>
                                        <TableHead>Text</TableHead>
                                        <TableHead>Status</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {messages.map((msg) => (
                                        <TableRow key={msg.id}>
                                            <TableCell className="whitespace-nowrap text-xs text-muted-foreground">
                                                {msg.createdAt}
                                            </TableCell>
                                            <TableCell className="whitespace-nowrap text-xs font-medium">
                                                {msg.directionLabel}
                                            </TableCell>
                                            <TableCell className="max-w-lg whitespace-pre-wrap text-sm">
                                                {msg.body}
                                            </TableCell>
                                            <TableCell>
                                                <StatusBadge color={msg.statusColor} label={msg.statusLabel} />
                                            </TableCell>
                                        </TableRow>
                                    ))}
                                </TableBody>
                            </Table>
                        )}
                    </CardContent>
                </Card>
            </div>

            <ConfirmDialog
                open={optOutOpen}
                onOpenChange={setOptOutOpen}
                title="Stop texting this person?"
                description="They won’t get any more broadcasts. To start again, they need to text START to the shop’s number from their phone, which records their consent again."
                confirmLabel="Opt them out"
                destructive
                onConfirm={() =>
                    router.post(
                        `/admin/subscribers/${subscriber.id}/opt-out`,
                        {},
                        {
                            onFinish: () => setOptOutOpen(false),
                        },
                    )
                }
            />

            <ConfirmDialog
                open={deleteOpen}
                onOpenChange={setDeleteOpen}
                title="Delete this subscriber?"
                description="This removes their wait-list record permanently."
                confirmLabel="Delete"
                destructive
                onConfirm={() =>
                    router.delete(`/admin/subscribers/${subscriber.id}`, {
                        onFinish: () => setDeleteOpen(false),
                    })
                }
            />
        </AdminLayout>
    );
}
