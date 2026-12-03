import { useState, type FormEvent } from 'react';
import { Link, router, useForm } from '@inertiajs/react';
import { ArrowLeft, Clock, Pencil, Send, Smartphone, Trash2, X } from 'lucide-react';
import { ConfirmDialog } from '@/components/admin/ConfirmDialog';
import { Pagination } from '@/components/admin/Pagination';
import { StatusBadge } from '@/components/admin/StatusBadge';
import { Alert } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Checkbox } from '@/components/ui/checkbox';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input, Select } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { AdminLayout } from '@/layouts/AdminLayout';
import type { Paginator } from '@/types/admin';

interface RecipientRow {
    id: number;
    name: string | null;
    toFormatted: string;
    status: string;
    statusLabel: string;
    statusColor: string;
    errorReason: string | null;
    sentAt: string | null;
    deliveredAt: string | null;
}

interface BroadcastShowProps {
    broadcast: {
        id: number;
        body: string;
        fullText: string;
        lengthSummary: string;
        alphabetWarning: string | null;
        reachSummary: string;
        confirmationSummary: string;
        status: string;
        statusLabel: string;
        statusColor: string;
        isEditable: boolean;
        isScheduled: boolean;
        hasStarted: boolean;
        audienceLabel: string;
        whenLabel: string | null;
        dropName: string | null;
        defaultScheduleFor: string | null;
        resultsSummary: string | null;
    };
    recipients: Paginator<RecipientRow>;
    recipientStatus: string;
    inQuietHoursNow: boolean;
}

function isLocalQuietHour(datetimeLocal: string): boolean {
    const timePart = datetimeLocal.split('T')[1];
    if (!timePart) return false;
    const hour = Number.parseInt(timePart.split(':')[0] ?? '', 10);
    if (Number.isNaN(hour)) return false;
    return hour >= 20 || hour < 8;
}

export default function BroadcastsShow({
    broadcast,
    recipients,
    recipientStatus,
    inQuietHoursNow,
}: BroadcastShowProps) {
    const [scheduleOpen, setScheduleOpen] = useState(false);
    const [sendNowOpen, setSendNowOpen] = useState(false);
    const [sendNowQuietConfirm, setSendNowQuietConfirm] = useState(false);
    const [unscheduleOpen, setUnscheduleOpen] = useState(false);
    const [deleteOpen, setDeleteOpen] = useState(false);

    const scheduleForm = useForm({
        scheduled_for: broadcast.defaultScheduleFor ?? '',
        send_during_quiet_hours: false,
    });

    function submitSchedule(event: FormEvent) {
        event.preventDefault();
        scheduleForm.post(`/admin/sms-broadcasts/${broadcast.id}/schedule`, {
            onSuccess: () => setScheduleOpen(false),
        });
    }

    function submitSendNow(event: FormEvent) {
        event.preventDefault();
        router.post(
            `/admin/sms-broadcasts/${broadcast.id}/send-now`,
            { send_during_quiet_hours: sendNowQuietConfirm },
            { onFinish: () => setSendNowOpen(false) },
        );
    }

    const scheduleInQuietHours = isLocalQuietHour(scheduleForm.data.scheduled_for);

    return (
        <AdminLayout
            title="Broadcast"
            subtitle={broadcast.audienceLabel}
            actions={
                <div className="flex flex-wrap items-center gap-2">
                    <Button variant="outline" size="sm" asChild>
                        <Link href="/admin/sms-broadcasts">
                            <ArrowLeft className="size-4" />
                            Broadcasts
                        </Link>
                    </Button>
                    {broadcast.isEditable && (
                        <>
                            <Button variant="outline" size="sm" asChild>
                                <Link href={`/admin/sms-broadcasts/${broadcast.id}/edit`}>
                                    <Pencil className="size-4" />
                                    Edit
                                </Link>
                            </Button>
                            <Button
                                variant="outline"
                                size="sm"
                                onClick={() => router.post(`/admin/sms-broadcasts/${broadcast.id}/send-test`)}
                            >
                                <Smartphone className="size-4" />
                                Send a test to me
                            </Button>
                            <Button variant="outline" size="sm" onClick={() => setScheduleOpen(true)}>
                                <Clock className="size-4" />
                                {broadcast.isScheduled ? 'Reschedule' : 'Schedule'}
                            </Button>
                            {broadcast.isScheduled && (
                                <Button variant="outline" size="sm" onClick={() => setUnscheduleOpen(true)}>
                                    <X className="size-4" />
                                    Cancel schedule
                                </Button>
                            )}
                            <Button size="sm" onClick={() => setSendNowOpen(true)}>
                                <Send className="size-4" />
                                Send now
                            </Button>
                            <Button variant="destructive" size="sm" onClick={() => setDeleteOpen(true)}>
                                <Trash2 className="size-4" />
                                Delete
                            </Button>
                        </>
                    )}
                </div>
            }
        >
            <div className="space-y-6">
                <Card>
                    <CardHeader className="flex flex-row items-center justify-between gap-4">
                        <div>
                            <CardTitle>What subscribers receive</CardTitle>
                            <CardDescription>
                                {broadcast.reachSummary}
                                {broadcast.whenLabel ? ` · ${broadcast.whenLabel}` : ''}
                                {broadcast.dropName ? ` · ${broadcast.dropName}` : ''}
                            </CardDescription>
                        </div>
                        <StatusBadge color={broadcast.statusColor} label={broadcast.statusLabel} />
                    </CardHeader>
                    <CardContent className="space-y-3">
                        <div className="rounded-lg border border-border bg-muted/40 p-4">
                            <p className="whitespace-pre-wrap text-sm">{broadcast.fullText}</p>
                        </div>
                        <p className="text-xs text-muted-foreground">{broadcast.lengthSummary}</p>
                        {broadcast.alphabetWarning && (
                            <Alert variant="warning" className="py-2 text-xs">
                                {broadcast.alphabetWarning}
                            </Alert>
                        )}
                        {broadcast.resultsSummary && (
                            <p className="text-sm font-medium text-foreground">{broadcast.resultsSummary}</p>
                        )}
                    </CardContent>
                </Card>

                {/* Recipients */}
                {broadcast.hasStarted && (
                    <Card>
                        <CardHeader className="flex flex-row items-center justify-between gap-4">
                            <CardTitle>Recipients</CardTitle>
                            <Select
                                value={recipientStatus}
                                onChange={(e) =>
                                    router.get(
                                        `/admin/sms-broadcasts/${broadcast.id}`,
                                        {
                                            recipient_status: e.target.value !== 'all' ? e.target.value : undefined,
                                        },
                                        { preserveState: true, replace: true },
                                    )
                                }
                                className="w-44"
                                aria-label="Filter recipient status"
                            >
                                <option value="all">All statuses</option>
                                <option value="delivered">Delivered</option>
                                <option value="sent">Sent</option>
                                <option value="queued">Queued</option>
                                <option value="undelivered">Undelivered</option>
                                <option value="failed">Failed</option>
                                <option value="skipped">Skipped</option>
                            </Select>
                        </CardHeader>
                        <CardContent className="p-0">
                            {recipients.data.length === 0 ? (
                                <p className="p-8 text-center text-sm text-muted-foreground">No recipients match.</p>
                            ) : (
                                <Table>
                                    <TableHeader>
                                        <TableRow>
                                            <TableHead>Subscriber</TableHead>
                                            <TableHead>Mobile</TableHead>
                                            <TableHead>Status</TableHead>
                                            <TableHead>Sent</TableHead>
                                            <TableHead>Delivered</TableHead>
                                        </TableRow>
                                    </TableHeader>
                                    <TableBody>
                                        {recipients.data.map((r) => (
                                            <TableRow key={r.id}>
                                                <TableCell>{r.name ?? '—'}</TableCell>
                                                <TableCell className="text-sm">{r.toFormatted}</TableCell>
                                                <TableCell>
                                                    <StatusBadge color={r.statusColor} label={r.statusLabel} />
                                                    {r.errorReason && (
                                                        <p className="mt-1 text-xs text-muted-foreground">
                                                            {r.errorReason}
                                                        </p>
                                                    )}
                                                </TableCell>
                                                <TableCell className="text-xs text-muted-foreground">
                                                    {r.sentAt ?? '—'}
                                                </TableCell>
                                                <TableCell className="text-xs text-muted-foreground">
                                                    {r.deliveredAt ?? '—'}
                                                </TableCell>
                                            </TableRow>
                                        ))}
                                    </TableBody>
                                </Table>
                            )}
                            <Pagination paginator={recipients} />
                        </CardContent>
                    </Card>
                )}
            </div>

            {/* Schedule dialog */}
            <Dialog open={scheduleOpen} onOpenChange={setScheduleOpen}>
                <DialogContent>
                    <DialogHeader>
                        <DialogTitle>When should it send?</DialogTitle>
                    </DialogHeader>
                    <form onSubmit={submitSchedule} className="space-y-4">
                        <div className="space-y-1.5">
                            <Label htmlFor="scheduled_for">Send at (Melbourne time)</Label>
                            <Input
                                id="scheduled_for"
                                type="datetime-local"
                                value={scheduleForm.data.scheduled_for}
                                onChange={(e) => scheduleForm.setData('scheduled_for', e.target.value)}
                                required
                            />
                            {scheduleForm.errors.scheduled_for && (
                                <p className="text-xs text-destructive">{scheduleForm.errors.scheduled_for}</p>
                            )}
                        </div>

                        {scheduleInQuietHours && (
                            <label className="flex items-start gap-2.5 text-sm cursor-pointer">
                                <Checkbox
                                    checked={scheduleForm.data.send_during_quiet_hours}
                                    onCheckedChange={(checked) =>
                                        scheduleForm.setData('send_during_quiet_hours', checked === true)
                                    }
                                />
                                <span>
                                    Send anyway. It’s between 8pm and 8am in Melbourne, when people may be asleep.
                                </span>
                            </label>
                        )}

                        <DialogFooter>
                            <Button type="button" variant="outline" onClick={() => setScheduleOpen(false)}>
                                Cancel
                            </Button>
                            <Button type="submit" disabled={scheduleForm.processing}>
                                Schedule
                            </Button>
                        </DialogFooter>
                    </form>
                </DialogContent>
            </Dialog>

            {/* Send now dialog */}
            <Dialog open={sendNowOpen} onOpenChange={setSendNowOpen}>
                <DialogContent>
                    <DialogHeader>
                        <DialogTitle>Send this broadcast now?</DialogTitle>
                        <DialogDescription>{broadcast.confirmationSummary}</DialogDescription>
                    </DialogHeader>
                    <form onSubmit={submitSendNow} className="space-y-4">
                        {inQuietHoursNow && (
                            <label className="flex items-start gap-2.5 text-sm cursor-pointer">
                                <Checkbox
                                    checked={sendNowQuietConfirm}
                                    onCheckedChange={(checked) => setSendNowQuietConfirm(checked === true)}
                                />
                                <span>
                                    Send anyway. It’s between 8pm and 8am in Melbourne, when people may be asleep.
                                </span>
                            </label>
                        )}
                        <DialogFooter>
                            <Button type="button" variant="outline" onClick={() => setSendNowOpen(false)}>
                                Cancel
                            </Button>
                            <Button type="submit">Send</Button>
                        </DialogFooter>
                    </form>
                </DialogContent>
            </Dialog>

            <ConfirmDialog
                open={unscheduleOpen}
                onOpenChange={setUnscheduleOpen}
                title="Cancel the scheduled send?"
                description="It goes back to being a draft. Nothing is sent."
                confirmLabel="Cancel schedule"
                onConfirm={() =>
                    router.post(
                        `/admin/sms-broadcasts/${broadcast.id}/unschedule`,
                        {},
                        {
                            onFinish: () => setUnscheduleOpen(false),
                        },
                    )
                }
            />

            <ConfirmDialog
                open={deleteOpen}
                onOpenChange={setDeleteOpen}
                title="Delete this broadcast?"
                description="This removes the draft broadcast permanently."
                confirmLabel="Delete"
                destructive
                onConfirm={() =>
                    router.delete(`/admin/sms-broadcasts/${broadcast.id}`, {
                        onFinish: () => setDeleteOpen(false),
                    })
                }
            />
        </AdminLayout>
    );
}
