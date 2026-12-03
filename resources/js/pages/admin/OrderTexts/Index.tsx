import { useEffect, useState, type FormEvent } from 'react';
import { Link, router, useForm } from '@inertiajs/react';
import { Send } from 'lucide-react';
import { ConfirmDialog } from '@/components/admin/ConfirmDialog';
import { Pagination } from '@/components/admin/Pagination';
import { StatusBadge } from '@/components/admin/StatusBadge';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Checkbox } from '@/components/ui/checkbox';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Select } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { AdminLayout } from '@/layouts/AdminLayout';
import type { Paginator } from '@/types/admin';

interface OrderTextRow {
    id: number;
    createdAt: string;
    sentAt: string | null;
    orders: { id: number; reference: string }[];
    customerName: string | null;
    toFormatted: string;
    status: string;
    statusLabel: string;
    statusColor: string;
    statusDescription: string | null;
    body: string;
    canSendNow: boolean;
}

interface OrderTextsIndexProps {
    orderTexts: Paginator<OrderTextRow>;
    drops: { id: number; name: string }[];
    defaultDropId: number | null;
    inQuietHours: boolean;
    statusOptions: { value: string; label: string }[];
    filters: { status: string };
}

export default function OrderTextsIndex({
    orderTexts,
    drops,
    defaultDropId,
    inQuietHours,
    statusOptions,
    filters,
}: OrderTextsIndexProps) {
    const [selectedIds, setSelectedIds] = useState<number[]>([]);
    const [dropModalOpen, setDropModalOpen] = useState(false);
    const [sendOneTarget, setSendOneTarget] = useState<OrderTextRow | null>(null);
    const [bulkConfirmOpen, setBulkConfirmOpen] = useState(false);
    const [dropPreview, setDropPreview] = useState<{
        recipients?: number;
        estimatedCostFormatted?: string;
        confirmation?: string;
    } | null>(null);

    const dropForm = useForm({
        drop_id: String(defaultDropId ?? drops[0]?.id ?? ''),
        quiet_hours_confirmed: false,
    });

    useEffect(() => {
        if (!dropModalOpen || !dropForm.data.drop_id) return;
        let active = true;
        fetch(`/admin/order-texts/drops/${dropForm.data.drop_id}/preview`, {
            headers: { Accept: 'application/json' },
        })
            .then((res) => (res.ok ? res.json() : null))
            .then((data) => {
                if (active && data) {
                    setDropPreview(data as typeof dropPreview);
                }
            })
            .catch(() => {});
        return () => {
            active = false;
        };
    }, [dropModalOpen, dropForm.data.drop_id]);

    function submitSendDrop(event: FormEvent) {
        event.preventDefault();
        dropForm.transform((data) => ({
            drop_id: Number.parseInt(data.drop_id, 10),
            quiet_hours_confirmed: data.quiet_hours_confirmed,
        }));
        dropForm.post('/admin/order-texts/send-drop', {
            onSuccess: () => setDropModalOpen(false),
        });
    }

    const allIds = orderTexts.data.map((r) => r.id);
    const allSelected = allIds.length > 0 && allIds.every((id) => selectedIds.includes(id));

    return (
        <AdminLayout
            title="Order texts"
            subtitle="Order confirmation SMS texts and quiet-hours queue."
            actions={
                <Button onClick={() => setDropModalOpen(true)}>
                    <Send className="size-4" />
                    Text a drop’s orders
                </Button>
            }
        >
            <div className="space-y-4">
                <div className="flex flex-wrap items-center justify-between gap-3">
                    <Select
                        value={filters.status}
                        onChange={(e) =>
                            router.get(
                                '/admin/order-texts',
                                { status: e.target.value !== 'all' ? e.target.value : undefined },
                                { preserveState: true, replace: true },
                            )
                        }
                        className="w-48"
                        aria-label="Filter by status"
                    >
                        <option value="all">All statuses</option>
                        {statusOptions.map((opt) => (
                            <option key={opt.value} value={opt.value}>
                                {opt.label}
                            </option>
                        ))}
                    </Select>

                    {selectedIds.length > 0 && (
                        <Button size="sm" onClick={() => setBulkConfirmOpen(true)}>
                            <Send className="size-4" />
                            Send {selectedIds.length} selected now
                        </Button>
                    )}
                </div>

                <Card>
                    <CardContent className="p-0">
                        {orderTexts.data.length === 0 ? (
                            <p className="p-10 text-center text-sm text-muted-foreground">No order texts yet.</p>
                        ) : (
                            <Table>
                                <TableHeader>
                                    <TableRow>
                                        <TableHead className="w-10">
                                            <Checkbox
                                                checked={allSelected}
                                                onCheckedChange={(checked) =>
                                                    setSelectedIds(checked === true ? allIds : [])
                                                }
                                                aria-label="Select all"
                                            />
                                        </TableHead>
                                        <TableHead>Saved</TableHead>
                                        <TableHead>Order</TableHead>
                                        <TableHead>Mobile</TableHead>
                                        <TableHead>Status</TableHead>
                                        <TableHead>Sent</TableHead>
                                        <TableHead>Text</TableHead>
                                        <TableHead className="text-right">Actions</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {orderTexts.data.map((row) => (
                                        <TableRow key={row.id}>
                                            <TableCell>
                                                <Checkbox
                                                    checked={selectedIds.includes(row.id)}
                                                    onCheckedChange={(checked) =>
                                                        setSelectedIds((prev) =>
                                                            checked === true
                                                                ? [...prev, row.id]
                                                                : prev.filter((id) => id !== row.id),
                                                        )
                                                    }
                                                    aria-label={`Select text ${row.id}`}
                                                />
                                            </TableCell>
                                            <TableCell className="whitespace-nowrap text-xs text-muted-foreground">
                                                {row.createdAt}
                                            </TableCell>
                                            <TableCell>
                                                <div className="flex flex-wrap gap-1.5">
                                                    {row.orders.map((ord) => (
                                                        <Link
                                                            key={ord.id}
                                                            href={`/admin/orders/${ord.id}`}
                                                            className="font-mono text-xs font-medium hover:underline"
                                                        >
                                                            {ord.reference}
                                                        </Link>
                                                    ))}
                                                </div>
                                                {row.customerName && (
                                                    <p className="text-xs text-muted-foreground">{row.customerName}</p>
                                                )}
                                            </TableCell>
                                            <TableCell className="whitespace-nowrap text-sm">
                                                {row.toFormatted}
                                            </TableCell>
                                            <TableCell>
                                                <StatusBadge color={row.statusColor} label={row.statusLabel} />
                                                {row.statusDescription && (
                                                    <p className="mt-1 text-xs text-muted-foreground">
                                                        {row.statusDescription}
                                                    </p>
                                                )}
                                            </TableCell>
                                            <TableCell className="whitespace-nowrap text-xs text-muted-foreground">
                                                {row.sentAt ?? '—'}
                                            </TableCell>
                                            <TableCell className="max-w-xs truncate text-xs text-muted-foreground">
                                                {row.body}
                                            </TableCell>
                                            <TableCell className="text-right">
                                                {row.canSendNow && (
                                                    <Button
                                                        variant="outline"
                                                        size="sm"
                                                        onClick={() => setSendOneTarget(row)}
                                                    >
                                                        <Send className="size-3.5" />
                                                        Send now
                                                    </Button>
                                                )}
                                            </TableCell>
                                        </TableRow>
                                    ))}
                                </TableBody>
                            </Table>
                        )}
                        <Pagination paginator={orderTexts} />
                    </CardContent>
                </Card>
            </div>

            {/* Text a drop's orders modal */}
            <Dialog open={dropModalOpen} onOpenChange={setDropModalOpen}>
                <DialogContent>
                    <DialogHeader>
                        <DialogTitle>Text a drop’s customers now</DialogTitle>
                        <DialogDescription>
                            Everyone with an order still to collect or be delivered who hasn’t had their text gets it
                            now, one text per person. Texts waiting for 8am go now too.
                        </DialogDescription>
                    </DialogHeader>
                    <form onSubmit={submitSendDrop} className="space-y-4">
                        <div className="space-y-1.5">
                            <Label htmlFor="send_drop_id">Drop</Label>
                            <Select
                                id="send_drop_id"
                                value={dropForm.data.drop_id}
                                onChange={(e) => dropForm.setData('drop_id', e.target.value)}
                                required
                            >
                                {drops.map((d) => (
                                    <option key={d.id} value={d.id}>
                                        {d.name}
                                    </option>
                                ))}
                            </Select>
                        </div>

                        {dropPreview?.confirmation && (
                            <p className="rounded-lg bg-muted/60 px-3 py-2 text-xs text-muted-foreground">
                                {dropPreview.confirmation}
                            </p>
                        )}

                        {inQuietHours && (
                            <div className="space-y-1.5">
                                <label className="flex items-start gap-2.5 text-sm cursor-pointer">
                                    <Checkbox
                                        checked={dropForm.data.quiet_hours_confirmed}
                                        onCheckedChange={(checked) =>
                                            dropForm.setData('quiet_hours_confirmed', checked === true)
                                        }
                                    />
                                    <span>It’s between 8pm and 8am. Text customers now anyway.</span>
                                </label>
                                {dropForm.errors.quiet_hours_confirmed && (
                                    <p className="text-xs text-destructive">{dropForm.errors.quiet_hours_confirmed}</p>
                                )}
                            </div>
                        )}

                        <DialogFooter>
                            <Button type="button" variant="outline" onClick={() => setDropModalOpen(false)}>
                                Cancel
                            </Button>
                            <Button type="submit" disabled={dropForm.processing}>
                                Send texts
                            </Button>
                        </DialogFooter>
                    </form>
                </DialogContent>
            </Dialog>

            {/* Send one confirm */}
            <ConfirmDialog
                open={sendOneTarget !== null}
                onOpenChange={(open) => !open && setSendOneTarget(null)}
                title="Send this text now?"
                description={
                    inQuietHours
                        ? 'It’s quiet hours, between 8pm and 8am. It goes out straight away rather than at 8am.'
                        : undefined
                }
                confirmLabel="Send now"
                onConfirm={() => {
                    if (sendOneTarget) {
                        router.post(
                            `/admin/order-texts/${sendOneTarget.id}/send`,
                            {},
                            {
                                onFinish: () => setSendOneTarget(null),
                            },
                        );
                    }
                }}
            />

            {/* Bulk send confirm */}
            <ConfirmDialog
                open={bulkConfirmOpen}
                onOpenChange={setBulkConfirmOpen}
                title="Send the selected texts now?"
                description="Only texts still waiting are sent. Any already sent are left alone."
                confirmLabel="Send now"
                onConfirm={() => {
                    router.post(
                        '/admin/order-texts/send-bulk',
                        { message_ids: selectedIds },
                        {
                            onFinish: () => {
                                setBulkConfirmOpen(false);
                                setSelectedIds([]);
                            },
                        },
                    );
                }}
            />
        </AdminLayout>
    );
}
