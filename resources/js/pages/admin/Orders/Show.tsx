import { useState, type FormEvent } from 'react';
import { Link, router } from '@inertiajs/react';
import {
    ArrowLeft,
    Banknote,
    Check,
    CheckCircle2,
    ChevronDown,
    Copy,
    ExternalLink,
    Gift,
    Undo2,
    XCircle,
} from 'lucide-react';
import { ConfirmDialog } from '@/components/admin/ConfirmDialog';
import { StatusBadge } from '@/components/admin/StatusBadge';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';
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
import { AdminLayout } from '@/layouts/AdminLayout';

interface OrderShowProps {
    order: {
        id: number;
        reference: string;
        subheading: string;
        status: string;
        statusLabel: string;
        statusColor: string;
        paymentMethod: string;
        paymentLabel: string;
        dropId: number;
        dropName: string;
        createdAt: string;
        paidAt: string | null;
        fulfilledAt: string | null;
        totalCents: number;
        totalFormatted: string;
        amountRefundedCents: number;
        amountRefundedFormatted: string | null;
        pageUrl: string;
        customerName: string | null;
        firstName: string | null;
        email: string | null;
        phone: string | null;
        phoneReadable: string | null;
        deliveryMethod: string;
        deliveryLabel: string;
        deliveryDayFormatted: string | null;
        addressFormatted: string | null;
        stripePaymentIntentId: string | null;
        stripeCheckoutSessionId: string | null;
        isCashOwed: boolean;
        canTakeFreeItems: boolean;
        canRemoveFreeItem: boolean;
    };
    itemsHeading: string;
    customerOrders: {
        id: number;
        reference: string;
        status: string;
        statusLabel: string;
        statusColor: string;
        note: string | null;
        items: { id: number; line: string; free: boolean }[];
    }[];
    handOver: {
        canHandOver: boolean;
        canOneTap: boolean;
        defaultOrderIds: number[];
        choices: { id: number; label: string; description: string; canHandOver: boolean }[];
    };
    freeItemOptions: { id: number; label: string }[];
    freeLines: { id: number; label: string }[];
    feedback: {
        stars: string;
        rating: number;
        comment: string | null;
        updatedAt: string;
    } | null;
}

export default function OrdersShow({
    order,
    itemsHeading,
    customerOrders,
    handOver,
    freeItemOptions,
    freeLines,
    feedback,
}: OrderShowProps) {
    const [handOverOpen, setHandOverOpen] = useState(false);
    const [selectedOrderIds, setSelectedOrderIds] = useState<number[]>(handOver.defaultOrderIds);
    const [cashPaidOpen, setCashPaidOpen] = useState(false);
    const [cancelCashOpen, setCancelCashOpen] = useState(false);
    const [addFreeOpen, setAddFreeOpen] = useState(false);
    const [freeDropItemId, setFreeDropItemId] = useState<string>(
        freeItemOptions[0] ? String(freeItemOptions[0].id) : '',
    );
    const [freeQuantity, setFreeQuantity] = useState('1');
    const [removeFreeOpen, setRemoveFreeOpen] = useState(false);
    const [removeOrderItemId, setRemoveOrderItemId] = useState<string>(freeLines[0] ? String(freeLines[0].id) : '');
    const [copiedUrl, setCopiedUrl] = useState(false);

    const activeFreeDropItemId = freeItemOptions.some((opt) => String(opt.id) === freeDropItemId)
        ? freeDropItemId
        : freeItemOptions[0]
          ? String(freeItemOptions[0].id)
          : '';

    const activeRemoveOrderItemId = freeLines.some((line) => String(line.id) === removeOrderItemId)
        ? removeOrderItemId
        : freeLines[0]
          ? String(freeLines[0].id)
          : '';

    function handleMarkFulfilledClick() {
        if (handOver.canOneTap) {
            router.post(`/admin/orders/${order.id}/fulfill`, {
                order_ids: handOver.defaultOrderIds,
            });
            return;
        }
        setSelectedOrderIds(handOver.defaultOrderIds);
        setHandOverOpen(true);
    }

    function submitHandOver(event: FormEvent) {
        event.preventDefault();
        router.post(
            `/admin/orders/${order.id}/fulfill`,
            { order_ids: selectedOrderIds },
            { onSuccess: () => setHandOverOpen(false) },
        );
    }

    function submitAddFree(event: FormEvent) {
        event.preventDefault();
        if (!activeFreeDropItemId) return;
        router.post(
            `/admin/orders/${order.id}/free-items`,
            {
                drop_item_id: Number.parseInt(activeFreeDropItemId, 10),
                quantity: Number.parseInt(freeQuantity || '1', 10),
            },
            { onSuccess: () => setAddFreeOpen(false) },
        );
    }

    function submitRemoveFree(event: FormEvent) {
        event.preventDefault();
        if (!activeRemoveOrderItemId) return;
        router.delete(`/admin/orders/${order.id}/free-items`, {
            data: { order_item_id: Number.parseInt(activeRemoveOrderItemId, 10) },
            onSuccess: () => setRemoveFreeOpen(false),
        });
    }

    async function copyPageUrl() {
        await navigator.clipboard.writeText(order.pageUrl);
        setCopiedUrl(true);
        setTimeout(() => setCopiedUrl(false), 2000);
    }

    const whose = order.firstName ? `${order.firstName}’s` : 'their';

    return (
        <AdminLayout
            title={order.reference}
            subtitle={order.subheading}
            actions={
                <div className="flex flex-wrap items-center gap-2">
                    <Button variant="outline" size="sm" asChild>
                        <Link href="/admin/orders">
                            <ArrowLeft className="size-4" />
                            Orders
                        </Link>
                    </Button>
                    {handOver.canHandOver && (
                        <Button size="sm" onClick={handleMarkFulfilledClick}>
                            <CheckCircle2 className="size-4" />
                            Mark fulfilled
                        </Button>
                    )}
                    {order.isCashOwed && (
                        <>
                            <Button variant="secondary" size="sm" onClick={() => setCashPaidOpen(true)}>
                                <Banknote className="size-4" />
                                Cash received
                            </Button>
                            <Button variant="destructive" size="sm" onClick={() => setCancelCashOpen(true)}>
                                <XCircle className="size-4" />
                                Cancel order
                            </Button>
                        </>
                    )}
                    {order.canTakeFreeItems && (
                        <Button variant="outline" size="sm" onClick={() => setAddFreeOpen(true)}>
                            <Gift className="size-4" />
                            Add free item
                        </Button>
                    )}
                    {order.canRemoveFreeItem && (
                        <Button variant="outline" size="sm" onClick={() => setRemoveFreeOpen(true)}>
                            <Undo2 className="size-4" />
                            Remove free item
                        </Button>
                    )}
                </div>
            }
        >
            <div className="space-y-4">
                {/* What to pack */}
                <Card>
                    <CardHeader>
                        <CardTitle>{itemsHeading}</CardTitle>
                    </CardHeader>
                    <CardContent className="divide-y divide-border pt-0">
                        {customerOrders.map((co) => (
                            <div key={co.id} className="py-3 first:pt-0 last:pb-0">
                                {customerOrders.length > 1 && (
                                    <div className="mb-2 flex flex-wrap items-center gap-2 text-sm font-semibold">
                                        <Link href={`/admin/orders/${co.id}`} className="hover:underline">
                                            {co.reference}
                                        </Link>
                                        <StatusBadge color={co.statusColor} label={co.statusLabel} />
                                        {co.note && (
                                            <span className="font-normal text-muted-foreground">{co.note}</span>
                                        )}
                                    </div>
                                )}
                                <ul className="space-y-1.5 text-sm">
                                    {co.items.map((item) => (
                                        <li key={item.id} className="flex items-center gap-2">
                                            <span>{item.line}</span>
                                            {item.free && <Badge variant="success">Free</Badge>}
                                        </li>
                                    ))}
                                </ul>
                            </div>
                        ))}
                    </CardContent>
                </Card>

                {/* Collapsible details */}
                <details className="group rounded-xl border border-border bg-card">
                    <summary className="flex cursor-pointer items-center justify-between px-6 py-4 text-base font-semibold">
                        <span>Order</span>
                        <ChevronDown className="size-4 text-muted-foreground transition-transform group-open:rotate-180" />
                    </summary>
                    <div className="grid gap-4 border-t border-border px-6 py-4 text-sm sm:grid-cols-2">
                        <div>
                            <p className="text-xs text-muted-foreground">Reference</p>
                            <p className="font-mono font-medium">{order.reference}</p>
                        </div>
                        <div>
                            <p className="text-xs text-muted-foreground">Status</p>
                            <StatusBadge color={order.statusColor} label={order.statusLabel} />
                        </div>
                        <div>
                            <p className="text-xs text-muted-foreground">Payment</p>
                            <p>{order.paymentLabel}</p>
                        </div>
                        <div>
                            <p className="text-xs text-muted-foreground">Drop</p>
                            <Link href={`/admin/drops/${order.dropId}/edit`} className="underline">
                                {order.dropName}
                            </Link>
                        </div>
                        <div>
                            <p className="text-xs text-muted-foreground">Placed</p>
                            <p>{order.createdAt}</p>
                        </div>
                        <div>
                            <p className="text-xs text-muted-foreground">Paid</p>
                            <p>{order.paidAt ?? 'Not yet'}</p>
                        </div>
                        <div>
                            <p className="text-xs text-muted-foreground">Fulfilled</p>
                            <p>{order.fulfilledAt ?? 'Not yet'}</p>
                        </div>
                        <div>
                            <p className="text-xs text-muted-foreground">Total</p>
                            <p className="font-semibold">{order.totalFormatted}</p>
                        </div>
                        {order.amountRefundedFormatted && (
                            <div>
                                <p className="text-xs text-muted-foreground">Refunded</p>
                                <p>{order.amountRefundedFormatted}</p>
                            </div>
                        )}
                        <div className="sm:col-span-2">
                            <p className="mb-1 text-xs text-muted-foreground">Customer page</p>
                            <div className="flex flex-wrap items-center gap-2">
                                <a
                                    href={order.pageUrl}
                                    target="_blank"
                                    rel="noreferrer"
                                    className="inline-flex items-center gap-1 font-mono text-xs text-primary underline"
                                >
                                    {order.pageUrl}
                                    <ExternalLink className="size-3" />
                                </a>
                                <Button variant="ghost" size="sm" onClick={() => void copyPageUrl()}>
                                    {copiedUrl ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
                                </Button>
                            </div>
                        </div>
                    </div>
                </details>

                <details className="group rounded-xl border border-border bg-card">
                    <summary className="flex cursor-pointer items-center justify-between px-6 py-4 text-base font-semibold">
                        <span>Customer</span>
                        <ChevronDown className="size-4 text-muted-foreground transition-transform group-open:rotate-180" />
                    </summary>
                    <div className="grid gap-4 border-t border-border px-6 py-4 text-sm sm:grid-cols-3">
                        <div>
                            <p className="text-xs text-muted-foreground">Name</p>
                            <p>{order.customerName ?? 'Not given yet'}</p>
                        </div>
                        <div>
                            <p className="text-xs text-muted-foreground">Email</p>
                            {order.email ? (
                                <a href={`mailto:${order.email}`} className="text-primary underline">
                                    {order.email}
                                </a>
                            ) : (
                                <p>—</p>
                            )}
                        </div>
                        <div>
                            <p className="text-xs text-muted-foreground">Phone</p>
                            {order.phone ? (
                                <a href={`tel:${order.phone}`} className="text-primary underline">
                                    {order.phoneReadable ?? order.phone}
                                </a>
                            ) : (
                                <p>—</p>
                            )}
                        </div>
                    </div>
                </details>

                <details className="group rounded-xl border border-border bg-card">
                    <summary className="flex cursor-pointer items-center justify-between px-6 py-4 text-base font-semibold">
                        <span>Delivery</span>
                        <ChevronDown className="size-4 text-muted-foreground transition-transform group-open:rotate-180" />
                    </summary>
                    <div className="grid gap-4 border-t border-border px-6 py-4 text-sm sm:grid-cols-3">
                        <div>
                            <p className="text-xs text-muted-foreground">How</p>
                            <p>{order.deliveryLabel}</p>
                        </div>
                        {order.deliveryMethod === 'delivery' && (
                            <>
                                <div>
                                    <p className="text-xs text-muted-foreground">Night</p>
                                    <p>{order.deliveryDayFormatted ?? 'Either night'}</p>
                                </div>
                                <div>
                                    <p className="text-xs text-muted-foreground">Address</p>
                                    <p>{order.addressFormatted ?? '—'}</p>
                                </div>
                            </>
                        )}
                    </div>
                </details>

                {feedback && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Feedback</CardTitle>
                        </CardHeader>
                        <CardContent className="grid gap-4 text-sm sm:grid-cols-3">
                            <div>
                                <p className="text-xs text-muted-foreground">Rating</p>
                                <p className="font-medium">{feedback.stars}</p>
                            </div>
                            <div>
                                <p className="text-xs text-muted-foreground">Comment</p>
                                <p>{feedback.comment ?? 'No comment'}</p>
                            </div>
                            <div>
                                <p className="text-xs text-muted-foreground">Left</p>
                                <p>{feedback.updatedAt}</p>
                            </div>
                        </CardContent>
                    </Card>
                )}

                {order.paymentMethod === 'stripe' && (
                    <details className="group rounded-xl border border-border bg-card">
                        <summary className="flex cursor-pointer items-center justify-between px-6 py-4 text-base font-semibold">
                            <span>Stripe</span>
                            <ChevronDown className="size-4 text-muted-foreground transition-transform group-open:rotate-180" />
                        </summary>
                        <div className="grid gap-4 border-t border-border px-6 py-4 text-sm sm:grid-cols-2">
                            <div>
                                <p className="text-xs text-muted-foreground">Payment</p>
                                {order.stripePaymentIntentId ? (
                                    <a
                                        href={`https://dashboard.stripe.com/payments/${order.stripePaymentIntentId}`}
                                        target="_blank"
                                        rel="noreferrer"
                                        className="font-mono text-xs text-primary underline"
                                    >
                                        {order.stripePaymentIntentId}
                                    </a>
                                ) : (
                                    <p>Not paid yet</p>
                                )}
                            </div>
                            <div>
                                <p className="text-xs text-muted-foreground">Checkout session</p>
                                <p className="font-mono text-xs break-all">{order.stripeCheckoutSessionId ?? '—'}</p>
                            </div>
                        </div>
                    </details>
                )}
            </div>

            {/* Hand over checklist dialog */}
            <Dialog open={handOverOpen} onOpenChange={setHandOverOpen}>
                <DialogContent>
                    <DialogHeader>
                        <DialogTitle>
                            Hand over {whose} {customerOrders.length === 1 ? 'order' : 'orders'}?
                        </DialogTitle>
                        <DialogDescription>
                            Any cash order you tick will also be marked paid when handed over.
                        </DialogDescription>
                    </DialogHeader>
                    <form onSubmit={submitHandOver} className="space-y-4">
                        <div className="space-y-2.5">
                            {handOver.choices.map((choice) => {
                                const checked = selectedOrderIds.includes(choice.id);
                                return (
                                    <label
                                        key={choice.id}
                                        className="flex items-start gap-3 rounded-lg border border-border p-3 cursor-pointer"
                                    >
                                        <Checkbox
                                            checked={checked}
                                            disabled={!choice.canHandOver}
                                            onCheckedChange={(val) =>
                                                setSelectedOrderIds((prev) =>
                                                    val === true
                                                        ? [...prev, choice.id]
                                                        : prev.filter((id) => id !== choice.id),
                                                )
                                            }
                                        />
                                        <div className="text-sm">
                                            <p className="font-medium">{choice.label}</p>
                                            <p className="text-xs text-muted-foreground">{choice.description}</p>
                                        </div>
                                    </label>
                                );
                            })}
                        </div>
                        <DialogFooter>
                            <Button type="button" variant="outline" onClick={() => setHandOverOpen(false)}>
                                Cancel
                            </Button>
                            <Button type="submit" disabled={selectedOrderIds.length === 0}>
                                Mark fulfilled
                            </Button>
                        </DialogFooter>
                    </form>
                </DialogContent>
            </Dialog>

            {/* Cash received confirm */}
            <ConfirmDialog
                open={cashPaidOpen}
                onOpenChange={setCashPaidOpen}
                title={`Got ${order.totalFormatted} from ${order.customerName ?? 'them'}?`}
                confirmLabel="Yes, mark paid"
                onConfirm={() =>
                    router.post(
                        `/admin/orders/${order.id}/cash-received`,
                        {},
                        {
                            onFinish: () => setCashPaidOpen(false),
                        },
                    )
                }
            />

            {/* Cancel cash confirm */}
            <ConfirmDialog
                open={cancelCashOpen}
                onOpenChange={setCancelCashOpen}
                title={`Cancel ${order.customerName ?? 'this'}’s order?`}
                description="Its stock goes back on sale on the website."
                confirmLabel="Cancel order"
                destructive
                onConfirm={() =>
                    router.post(
                        `/admin/orders/${order.id}/cancel-cash`,
                        {},
                        {
                            onFinish: () => setCancelCashOpen(false),
                        },
                    )
                }
            />

            {/* Add free item */}
            <Dialog open={addFreeOpen} onOpenChange={setAddFreeOpen}>
                <DialogContent>
                    <DialogHeader>
                        <DialogTitle>Give {order.customerName ?? 'them'} something free</DialogTitle>
                        <DialogDescription>
                            It comes out of the drop’s stock. What they paid doesn’t change, and they aren’t told.
                        </DialogDescription>
                    </DialogHeader>
                    <form onSubmit={submitAddFree} className="space-y-4">
                        <div className="space-y-1.5">
                            <Label htmlFor="free_item_id">Item</Label>
                            <Select
                                id="free_item_id"
                                value={activeFreeDropItemId}
                                onChange={(e) => setFreeDropItemId(e.target.value)}
                                required
                            >
                                {freeItemOptions.map((opt) => (
                                    <option key={opt.id} value={opt.id}>
                                        {opt.label}
                                    </option>
                                ))}
                            </Select>
                        </div>
                        <div className="space-y-1.5">
                            <Label htmlFor="free_quantity">Quantity</Label>
                            <Input
                                id="free_quantity"
                                type="number"
                                min="1"
                                value={freeQuantity}
                                onChange={(e) => setFreeQuantity(e.target.value)}
                                required
                            />
                        </div>
                        <DialogFooter>
                            <Button type="button" variant="outline" onClick={() => setAddFreeOpen(false)}>
                                Cancel
                            </Button>
                            <Button type="submit">Add to order</Button>
                        </DialogFooter>
                    </form>
                </DialogContent>
            </Dialog>

            {/* Remove free item */}
            <Dialog open={removeFreeOpen} onOpenChange={setRemoveFreeOpen}>
                <DialogContent>
                    <DialogHeader>
                        <DialogTitle>Remove a free item?</DialogTitle>
                        <DialogDescription>It goes back on sale on the website.</DialogDescription>
                    </DialogHeader>
                    <form onSubmit={submitRemoveFree} className="space-y-4">
                        <div className="space-y-1.5">
                            <Label htmlFor="remove_order_item_id">Item</Label>
                            <Select
                                id="remove_order_item_id"
                                value={activeRemoveOrderItemId}
                                onChange={(e) => setRemoveOrderItemId(e.target.value)}
                                required
                            >
                                {freeLines.map((line) => (
                                    <option key={line.id} value={line.id}>
                                        {line.label}
                                    </option>
                                ))}
                            </Select>
                        </div>
                        <DialogFooter>
                            <Button type="button" variant="outline" onClick={() => setRemoveFreeOpen(false)}>
                                Cancel
                            </Button>
                            <Button type="submit" variant="destructive">
                                Remove
                            </Button>
                        </DialogFooter>
                    </form>
                </DialogContent>
            </Dialog>
        </AdminLayout>
    );
}
