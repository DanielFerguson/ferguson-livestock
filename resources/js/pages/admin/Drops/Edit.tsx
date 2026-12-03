import { useState, type FormEvent } from 'react';
import { Link, router, useForm } from '@inertiajs/react';
import {
    ArrowLeft,
    Banknote,
    Check,
    ClipboardCheck,
    Clock,
    Copy,
    CreditCard,
    KeyRound,
    Lock,
    Megaphone,
    Pencil,
    Plus,
    RefreshCw,
    ShoppingBag,
    Trash2,
    Ban,
} from 'lucide-react';
import { ConfirmDialog } from '@/components/admin/ConfirmDialog';
import { StatusBadge } from '@/components/admin/StatusBadge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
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
import { Switch } from '@/components/ui/switch';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { AdminLayout } from '@/layouts/AdminLayout';

interface DropDetail {
    id: number;
    name: string;
    opensAt: string;
    closesAt: string | null;
    published: boolean;
    announced: boolean;
    deliveryDays: string[];
    status: string;
    statusLabel: string;
    statusColor: string;
    isOpen: boolean;
    canUnpublish: boolean;
    acceptsEarlyOrders: boolean;
    hasEarlyToken: boolean;
    earlyAccessUrl: string | null;
    hasEnded: boolean;
    canDelete: boolean;
    preflightDescription: string;
}

interface DropItemRow {
    id: number;
    productId: number;
    productName: string;
    productType: string;
    stripePriceId: string;
    priceCents: number;
    priceFormatted: string;
    quantity: number | null;
    available: number | null;
    committed: number;
    maxPerOrder: number;
    hasOwnStock: boolean;
    isBundle: boolean;
    sharedStockNote: string | null;
    canRemove: boolean;
    removeBlocker: string | null;
}

interface DropRevenueProp {
    revenueCents: number;
    revenueFormatted: string;
    refundedCents: number;
    refundedFormatted: string;
    orders: number;
    beefCents: number;
    beefFormatted: string;
    deliveryFeesCents: number;
    deliveryFeesFormatted: string;
    averageOrderFormatted: string;
    cashOwedCents: number;
    cashOwedFormatted: string;
    cashOrders: number;
    atCheckoutCents: number;
    atCheckoutFormatted: string;
    ordersAtCheckout: number;
}

interface ProductOption {
    id: number;
    name: string;
    productType: string;
    hasOwnStock: boolean;
    isBundle: boolean;
    sharedStockNote: string | null;
}

interface StripePriceOption {
    id: string;
    label: string;
    unitAmount: number | null;
    productName: string | null;
}

interface DropsEditProps {
    drop: DropDetail;
    items: DropItemRow[];
    revenue: DropRevenueProp;
    productOptions: ProductOption[];
    stripePrices: StripePriceOption[];
}

function centsToDollars(cents: number): string {
    return (cents / 100).toFixed(2);
}

function formatLocalDateTime(value: string): string {
    const parsed = new Date(value);
    if (Number.isNaN(parsed.getTime())) {
        return value;
    }

    return parsed.toLocaleString('en-AU', {
        day: 'numeric',
        month: 'short',
        year: 'numeric',
        hour: 'numeric',
        minute: '2-digit',
        hour12: true,
    });
}

export default function DropsEdit({ drop, items, revenue, productOptions, stripePrices }: DropsEditProps) {
    const form = useForm({
        name: drop.name,
        opens_at: drop.opensAt,
        closes_at: drop.closesAt ?? '',
        published: drop.published,
        announced: drop.announced,
        delivery_days: drop.deliveryDays,
    });

    const [itemModalOpen, setItemModalOpen] = useState(false);
    const [editingItem, setEditingItem] = useState<DropItemRow | null>(null);
    const [itemErrors, setItemErrors] = useState<Record<string, string>>({});
    const [itemProcessing, setItemProcessing] = useState(false);
    const [confirmAction, setConfirmAction] = useState<
        null | 'close' | 'duplicate' | 'delete' | 'enableEarly' | 'replaceEarly' | 'disableEarly'
    >(null);
    const [copiedEarly, setCopiedEarly] = useState(false);

    const itemForm = useForm({
        product_id: '',
        stripe_price_id: '',
        price_dollars: '',
        quantity: '',
        max_per_order: '10',
    });

    function submitDrop(event: FormEvent) {
        event.preventDefault();
        form.patch(`/admin/drops/${drop.id}`);
    }

    function openAddItemModal() {
        setEditingItem(null);
        setItemErrors({});
        itemForm.setData({
            product_id: productOptions[0] ? String(productOptions[0].id) : '',
            stripe_price_id: '',
            price_dollars: '',
            quantity: '',
            max_per_order: '10',
        });
        setItemModalOpen(true);
    }

    function openEditItemModal(item: DropItemRow) {
        setEditingItem(item);
        setItemErrors({});
        itemForm.setData({
            product_id: String(item.productId),
            stripe_price_id: item.stripePriceId,
            price_dollars: centsToDollars(item.priceCents),
            quantity: item.quantity === null ? '' : String(item.quantity),
            max_per_order: String(item.maxPerOrder),
        });
        setItemModalOpen(true);
    }

    const selectedProduct = productOptions.find((p) => String(p.id) === itemForm.data.product_id);

    function handleStripePriceChange(priceId: string) {
        itemForm.setData('stripe_price_id', priceId);
        const match = stripePrices.find((p) => p.id === priceId);
        if (match && match.unitAmount !== null) {
            itemForm.setData('price_dollars', centsToDollars(match.unitAmount));
        }
    }

    function submitItem(event: FormEvent) {
        event.preventDefault();
        const priceCents = Math.round(Number.parseFloat(itemForm.data.price_dollars || '0') * 100);
        const quantityVal =
            selectedProduct?.hasOwnStock && itemForm.data.quantity !== ''
                ? Number.parseInt(itemForm.data.quantity, 10)
                : null;
        const maxPerOrder =
            selectedProduct?.productType === 'delivery'
                ? null
                : Number.parseInt(itemForm.data.max_per_order || '10', 10);

        router.post(
            `/admin/drops/${drop.id}/items`,
            {
                product_id: Number.parseInt(itemForm.data.product_id, 10),
                stripe_price_id: itemForm.data.stripe_price_id,
                price_cents: priceCents,
                quantity: quantityVal,
                max_per_order: maxPerOrder,
            },
            {
                preserveScroll: true,
                onStart: () => {
                    setItemProcessing(true);
                    setItemErrors({});
                },
                onError: (errors) => setItemErrors(errors),
                onSuccess: () => {
                    setItemErrors({});
                    setItemModalOpen(false);
                },
                onFinish: () => setItemProcessing(false),
            },
        );
    }

    async function copyEarlyUrl() {
        if (!drop.earlyAccessUrl) return;
        await navigator.clipboard.writeText(drop.earlyAccessUrl);
        setCopiedEarly(true);
        setTimeout(() => setCopiedEarly(false), 2000);
    }

    const ordersLine =
        revenue.orders === 0
            ? 'No orders yet'
            : `From ${revenue.orders} ${revenue.orders === 1 ? 'order' : 'orders'}${
                  revenue.refundedCents > 0 ? `, after ${revenue.refundedFormatted} refunded` : ''
              }`;

    const revenueCardCount = 3 + (revenue.cashOrders > 0 ? 1 : 0) + (revenue.ordersAtCheckout > 0 ? 1 : 0);
    const revenueGridCols =
        revenueCardCount === 5
            ? 'sm:grid-cols-3 lg:grid-cols-5'
            : revenueCardCount === 4
              ? 'sm:grid-cols-2 lg:grid-cols-4'
              : 'sm:grid-cols-3';

    return (
        <AdminLayout
            title={drop.name}
            subtitle={`${drop.statusLabel} · Opens ${formatLocalDateTime(drop.opensAt)}`}
            actions={
                <div className="flex flex-wrap items-center gap-2">
                    <Button variant="outline" size="sm" asChild>
                        <Link href="/admin/drops">
                            <ArrowLeft className="size-4" />
                            Drops
                        </Link>
                    </Button>
                    <Button
                        variant="outline"
                        size="sm"
                        onClick={() => router.post(`/admin/drops/${drop.id}/preflight`)}
                    >
                        <ClipboardCheck className="size-4" />
                        Run pre-flight check
                    </Button>
                    <Button variant="outline" size="sm" onClick={() => router.post(`/admin/drops/${drop.id}/announce`)}>
                        <Megaphone className="size-4" />
                        Announce by text
                    </Button>
                    {!drop.acceptsEarlyOrders && !drop.hasEnded && (
                        <Button variant="outline" size="sm" onClick={() => setConfirmAction('enableEarly')}>
                            <KeyRound className="size-4" />
                            Turn on early access
                        </Button>
                    )}
                    {drop.acceptsEarlyOrders && (
                        <Button variant="outline" size="sm" onClick={() => setConfirmAction('replaceEarly')}>
                            <RefreshCw className="size-4" />
                            New early access link
                        </Button>
                    )}
                    {drop.hasEarlyToken && (
                        <Button variant="outline" size="sm" onClick={() => setConfirmAction('disableEarly')}>
                            <Ban className="size-4" />
                            Turn off early access
                        </Button>
                    )}
                    <Button variant="outline" size="sm" onClick={() => setConfirmAction('duplicate')}>
                        <Copy className="size-4" />
                        Duplicate
                    </Button>
                    {drop.isOpen && (
                        <Button variant="destructive" size="sm" onClick={() => setConfirmAction('close')}>
                            <Lock className="size-4" />
                            Close now
                        </Button>
                    )}
                    {drop.canDelete && (
                        <Button variant="destructive" size="sm" onClick={() => setConfirmAction('delete')}>
                            <Trash2 className="size-4" />
                            Delete
                        </Button>
                    )}
                </div>
            }
        >
            <div className="space-y-6">
                {/* Revenue overview */}
                <div className={`grid gap-4 ${revenueGridCols}`}>
                    <Card>
                        <CardContent className="p-4">
                            <div className="flex items-center justify-between text-xs text-muted-foreground">
                                <span>Revenue</span>
                                <Banknote className="size-4" />
                            </div>
                            <p className="mt-1.5 text-2xl font-semibold">{revenue.revenueFormatted}</p>
                            <p className="mt-1 text-xs text-muted-foreground">{ordersLine}</p>
                        </CardContent>
                    </Card>
                    <Card>
                        <CardContent className="p-4">
                            <div className="flex items-center justify-between text-xs text-muted-foreground">
                                <span>Beef</span>
                                <ShoppingBag className="size-4" />
                            </div>
                            <p className="mt-1.5 text-2xl font-semibold">{revenue.beefFormatted}</p>
                            <p className="mt-1 text-xs text-muted-foreground">
                                Plus {revenue.deliveryFeesFormatted} in delivery fees
                            </p>
                        </CardContent>
                    </Card>
                    <Card>
                        <CardContent className="p-4">
                            <div className="flex items-center justify-between text-xs text-muted-foreground">
                                <span>Average order</span>
                                <CreditCard className="size-4" />
                            </div>
                            <p className="mt-1.5 text-2xl font-semibold">{revenue.averageOrderFormatted}</p>
                            <p className="mt-1 text-xs text-muted-foreground">Including delivery</p>
                        </CardContent>
                    </Card>
                    {revenue.cashOrders > 0 && (
                        <Card className="border-amber-300 dark:border-amber-500/40">
                            <CardContent className="p-4">
                                <div className="flex items-center justify-between text-xs text-muted-foreground">
                                    <span>Cash owed</span>
                                    <Clock className="size-4 text-amber-600" />
                                </div>
                                <p className="mt-1.5 text-2xl font-semibold text-amber-700 dark:text-amber-300">
                                    {revenue.cashOwedFormatted}
                                </p>
                                <p className="mt-1 text-xs text-muted-foreground">
                                    {revenue.cashOrders} cash {revenue.cashOrders === 1 ? 'order' : 'orders'} still to
                                    pay
                                </p>
                            </CardContent>
                        </Card>
                    )}
                    {revenue.ordersAtCheckout > 0 && (
                        <Card>
                            <CardContent className="p-4">
                                <div className="flex items-center justify-between text-xs text-muted-foreground">
                                    <span>At checkout</span>
                                    <CreditCard className="size-4" />
                                </div>
                                <p className="mt-1.5 text-2xl font-semibold">{revenue.atCheckoutFormatted}</p>
                                <p className="mt-1 text-xs text-muted-foreground">
                                    {revenue.ordersAtCheckout} {revenue.ordersAtCheckout === 1 ? 'order' : 'orders'} not
                                    paid yet
                                </p>
                            </CardContent>
                        </Card>
                    )}
                </div>

                {/* When and where form */}
                <form onSubmit={submitDrop}>
                    <Card>
                        <CardHeader className="flex flex-row items-center justify-between">
                            <div>
                                <CardTitle>When and where</CardTitle>
                            </div>
                            <StatusBadge color={drop.statusColor} label={drop.statusLabel} />
                        </CardHeader>
                        <CardContent className="space-y-4">
                            <div className="space-y-1.5">
                                <Label htmlFor="name">Name</Label>
                                <Input
                                    id="name"
                                    value={form.data.name}
                                    onChange={(e) => form.setData('name', e.target.value)}
                                    required
                                />
                                {form.errors.name && <p className="text-xs text-destructive">{form.errors.name}</p>}
                            </div>

                            <div className="grid gap-4 sm:grid-cols-2">
                                <div className="space-y-1.5">
                                    <Label htmlFor="opens_at">Orders open</Label>
                                    <Input
                                        id="opens_at"
                                        type="datetime-local"
                                        value={form.data.opens_at}
                                        onChange={(e) => form.setData('opens_at', e.target.value)}
                                        required
                                    />
                                    {form.errors.opens_at && (
                                        <p className="text-xs text-destructive">{form.errors.opens_at}</p>
                                    )}
                                </div>

                                <div className="space-y-1.5">
                                    <Label htmlFor="closes_at">Orders close (optional)</Label>
                                    <Input
                                        id="closes_at"
                                        type="datetime-local"
                                        value={form.data.closes_at}
                                        onChange={(e) => form.setData('closes_at', e.target.value)}
                                    />
                                    <p className="text-xs text-muted-foreground">
                                        Leave empty to stay open until it sells out, you close it, or the next drop
                                        opens.
                                    </p>
                                    {form.errors.closes_at && (
                                        <p className="text-xs text-destructive">{form.errors.closes_at}</p>
                                    )}
                                </div>
                            </div>

                            <div className="flex items-start gap-3 rounded-lg border border-border p-3.5">
                                <Switch
                                    id="published"
                                    checked={form.data.published}
                                    disabled={drop.published && !drop.canUnpublish}
                                    onCheckedChange={(checked) => form.setData('published', checked)}
                                />
                                <div className="space-y-0.5">
                                    <Label htmlFor="published">Published</Label>
                                    <p className="text-xs text-muted-foreground">
                                        {drop.published && !drop.canUnpublish
                                            ? 'Live or closed drops cannot return to draft. Use Close now if it is still open.'
                                            : 'Drafts are hidden from customers. A published drop goes live at its opening time, and closes the previous drop.'}
                                    </p>
                                    {form.errors.published && (
                                        <p className="text-xs text-destructive">{form.errors.published}</p>
                                    )}
                                </div>
                            </div>

                            {!form.data.published && (
                                <div className="flex items-start gap-3 rounded-lg border border-border p-3.5">
                                    <Switch
                                        id="announced"
                                        checked={form.data.announced}
                                        onCheckedChange={(checked) => form.setData('announced', checked)}
                                    />
                                    <div className="space-y-0.5">
                                        <Label htmlFor="announced">Announce the date on the website</Label>
                                        <p className="text-xs text-muted-foreground">
                                            Shows “Next drop: {'{date}'}” with a link to the wait list. The time,
                                            products and prices stay hidden until you publish.
                                        </p>
                                    </div>
                                </div>
                            )}

                            <div className="space-y-2">
                                <div className="flex items-center justify-between">
                                    <div>
                                        <Label>Delivery days</Label>
                                        <p className="text-xs text-muted-foreground">
                                            Customers choosing delivery pick one of these days.
                                        </p>
                                    </div>
                                    <Button
                                        type="button"
                                        variant="outline"
                                        size="sm"
                                        onClick={() => form.setData('delivery_days', [...form.data.delivery_days, ''])}
                                    >
                                        <Plus className="size-3.5" />
                                        Add a delivery day
                                    </Button>
                                </div>
                                <div className="space-y-2">
                                    {form.data.delivery_days.map((day, idx) => (
                                        <div key={idx} className="flex items-center gap-2">
                                            <Input
                                                type="date"
                                                value={day}
                                                onChange={(e) => {
                                                    const next = [...form.data.delivery_days];
                                                    next[idx] = e.target.value;
                                                    form.setData('delivery_days', next);
                                                }}
                                                className="max-w-xs"
                                                required
                                            />
                                            <Button
                                                type="button"
                                                variant="ghost"
                                                size="icon"
                                                onClick={() =>
                                                    form.setData(
                                                        'delivery_days',
                                                        form.data.delivery_days.filter((_, i) => i !== idx),
                                                    )
                                                }
                                            >
                                                <Trash2 className="size-4 text-destructive" />
                                            </Button>
                                        </div>
                                    ))}
                                </div>
                            </div>

                            <div className="pt-2">
                                <Button type="submit" disabled={form.processing}>
                                    {form.processing ? 'Saving…' : 'Save changes'}
                                </Button>
                            </div>
                        </CardContent>
                    </Card>
                </form>

                {/* Products on drop */}
                <Card>
                    <CardHeader className="flex flex-row items-center justify-between gap-4">
                        <div>
                            <CardTitle>Products</CardTitle>
                            <CardDescription>
                                Prices come from Stripe: choose each product’s price and the amount fills in.
                            </CardDescription>
                        </div>
                        <Button size="sm" onClick={openAddItemModal}>
                            <Plus className="size-4" />
                            Add a product
                        </Button>
                    </CardHeader>
                    <CardContent className="p-0">
                        {items.length === 0 ? (
                            <p className="px-6 pb-6 text-sm text-muted-foreground">
                                No products added to this drop yet.
                            </p>
                        ) : (
                            <Table>
                                <TableHeader>
                                    <TableRow>
                                        <TableHead>Product</TableHead>
                                        <TableHead>Stripe price</TableHead>
                                        <TableHead>Price</TableHead>
                                        <TableHead>Limit each</TableHead>
                                        <TableHead>Stock / Left</TableHead>
                                        <TableHead className="text-right">Actions</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {items.map((item) => (
                                        <TableRow key={item.id}>
                                            <TableCell className="font-medium">
                                                <div>{item.productName}</div>
                                                {item.sharedStockNote && (
                                                    <p className="text-xs font-normal text-muted-foreground">
                                                        {item.sharedStockNote}
                                                    </p>
                                                )}
                                            </TableCell>
                                            <TableCell className="font-mono text-xs text-muted-foreground">
                                                {item.stripePriceId}
                                            </TableCell>
                                            <TableCell>{item.priceFormatted}</TableCell>
                                            <TableCell>
                                                {item.productType === 'delivery' ? '—' : item.maxPerOrder}
                                            </TableCell>
                                            <TableCell className="text-sm text-muted-foreground">
                                                {item.hasOwnStock && item.quantity !== null
                                                    ? `${item.available ?? 0} of ${item.quantity} (${item.committed} held or sold)`
                                                    : item.isBundle
                                                      ? 'Uses component stock'
                                                      : '—'}
                                            </TableCell>
                                            <TableCell className="text-right">
                                                <div className="flex justify-end gap-1.5">
                                                    <Button
                                                        variant="outline"
                                                        size="sm"
                                                        onClick={() => openEditItemModal(item)}
                                                    >
                                                        <Pencil className="size-3.5" />
                                                        Edit
                                                    </Button>
                                                    <Button
                                                        variant="ghost"
                                                        size="sm"
                                                        disabled={!item.canRemove}
                                                        title={item.removeBlocker ?? 'Remove from drop'}
                                                        onClick={() =>
                                                            router.delete(`/admin/drops/${drop.id}/items/${item.id}`, {
                                                                preserveScroll: true,
                                                            })
                                                        }
                                                    >
                                                        <Trash2 className="size-3.5 text-destructive" />
                                                    </Button>
                                                </div>
                                            </TableCell>
                                        </TableRow>
                                    ))}
                                </TableBody>
                            </Table>
                        )}
                    </CardContent>
                </Card>

                {/* Early access & pre-flight */}
                <div className="grid gap-6 lg:grid-cols-2">
                    <Card>
                        <CardHeader>
                            <CardTitle>Early access</CardTitle>
                            <CardDescription>
                                A secret link for family and close friends to order before the drop is public. They use
                                the same stock as everyone else. Keep the drop unpublished until you want everyone to
                                see it.
                            </CardDescription>
                        </CardHeader>
                        <CardContent>
                            {drop.earlyAccessUrl ? (
                                <div className="flex flex-wrap items-center gap-2">
                                    <Input readOnly value={drop.earlyAccessUrl} className="font-mono text-xs" />
                                    <Button
                                        type="button"
                                        variant="outline"
                                        size="sm"
                                        onClick={() => void copyEarlyUrl()}
                                    >
                                        {copiedEarly ? <Check className="size-4" /> : <Copy className="size-4" />}
                                        {copiedEarly ? 'Copied' : 'Copy link'}
                                    </Button>
                                </div>
                            ) : (
                                <p className="text-sm text-muted-foreground">
                                    Off. Use “Turn on early access” above to get a link.
                                </p>
                            )}
                        </CardContent>
                    </Card>

                    <Card>
                        <CardHeader>
                            <CardTitle>Pre-flight check</CardTitle>
                        </CardHeader>
                        <CardContent>
                            <p className="text-sm text-muted-foreground">{drop.preflightDescription}</p>
                        </CardContent>
                    </Card>
                </div>
            </div>

            {/* Add / Edit Drop Item Dialog */}
            <Dialog open={itemModalOpen} onOpenChange={setItemModalOpen}>
                <DialogContent>
                    <DialogHeader>
                        <DialogTitle>{editingItem ? `Edit ${editingItem.productName}` : 'Add a product'}</DialogTitle>
                        <DialogDescription>Choose a product and active Stripe price in AUD.</DialogDescription>
                    </DialogHeader>
                    <form onSubmit={submitItem} className="space-y-4">
                        <div className="space-y-1.5">
                            <Label htmlFor="item_product_id">Product</Label>
                            <Select
                                id="item_product_id"
                                value={itemForm.data.product_id}
                                disabled={editingItem !== null && editingItem.committed > 0}
                                onChange={(e) => itemForm.setData('product_id', e.target.value)}
                                required
                            >
                                {productOptions.map((opt) => (
                                    <option key={opt.id} value={opt.id}>
                                        {opt.name}
                                    </option>
                                ))}
                            </Select>
                            {selectedProduct?.sharedStockNote && (
                                <p className="text-xs text-muted-foreground">{selectedProduct.sharedStockNote}</p>
                            )}
                            {itemErrors.product_id && (
                                <p className="text-xs text-destructive">{itemErrors.product_id}</p>
                            )}
                        </div>

                        <div className="space-y-1.5">
                            <Label htmlFor="item_stripe_price_id">Stripe price</Label>
                            {stripePrices.length > 0 ? (
                                <Select
                                    id="item_stripe_price_id"
                                    value={itemForm.data.stripe_price_id}
                                    onChange={(e) => handleStripePriceChange(e.target.value)}
                                    required
                                >
                                    <option value="">Choose a price from Stripe</option>
                                    {stripePrices.map((price) => (
                                        <option key={price.id} value={price.id}>
                                            {price.label}
                                        </option>
                                    ))}
                                </Select>
                            ) : (
                                <Input
                                    id="item_stripe_price_id"
                                    placeholder="price_..."
                                    value={itemForm.data.stripe_price_id}
                                    onChange={(e) => itemForm.setData('stripe_price_id', e.target.value)}
                                    required
                                />
                            )}
                            <p className="text-xs text-muted-foreground">
                                Active, one-time prices in AUD. Can’t see yours? Check it’s live and not archived.
                            </p>
                            {itemErrors.stripe_price_id && (
                                <p className="text-xs text-destructive">{itemErrors.stripe_price_id}</p>
                            )}
                        </div>

                        <div className="grid gap-4 sm:grid-cols-2">
                            <div className="space-y-1.5">
                                <Label htmlFor="item_price">Price ($ AUD)</Label>
                                <Input
                                    id="item_price"
                                    type="number"
                                    step="0.01"
                                    min="0"
                                    value={itemForm.data.price_dollars}
                                    onChange={(e) => itemForm.setData('price_dollars', e.target.value)}
                                    required
                                />
                                {itemErrors.price_cents && (
                                    <p className="text-xs text-destructive">{itemErrors.price_cents}</p>
                                )}
                            </div>

                            {selectedProduct?.productType !== 'delivery' && (
                                <div className="space-y-1.5">
                                    <Label htmlFor="item_max">Limit each</Label>
                                    <Input
                                        id="item_max"
                                        type="number"
                                        min="1"
                                        value={itemForm.data.max_per_order}
                                        onChange={(e) => itemForm.setData('max_per_order', e.target.value)}
                                        required
                                    />
                                    {itemErrors.max_per_order && (
                                        <p className="text-xs text-destructive">{itemErrors.max_per_order}</p>
                                    )}
                                </div>
                            )}
                        </div>

                        {selectedProduct?.hasOwnStock && (
                            <div className="space-y-1.5">
                                <Label htmlFor="item_quantity">Stock</Label>
                                <Input
                                    id="item_quantity"
                                    type="number"
                                    min={editingItem ? Math.max(1, editingItem.committed) : 1}
                                    value={itemForm.data.quantity}
                                    onChange={(e) => itemForm.setData('quantity', e.target.value)}
                                    required
                                />
                                {itemErrors.quantity && (
                                    <p className="text-xs text-destructive">{itemErrors.quantity}</p>
                                )}
                            </div>
                        )}

                        {Object.entries(itemErrors)
                            .filter(
                                ([key]) =>
                                    ![
                                        'product_id',
                                        'stripe_price_id',
                                        'price_cents',
                                        'max_per_order',
                                        'quantity',
                                    ].includes(key),
                            )
                            .map(([key, message]) => (
                                <p key={key} className="text-xs text-destructive">
                                    {message}
                                </p>
                            ))}

                        <DialogFooter>
                            <Button type="button" variant="outline" onClick={() => setItemModalOpen(false)}>
                                Cancel
                            </Button>
                            <Button type="submit" disabled={itemProcessing}>
                                {itemProcessing ? 'Saving…' : 'Save product'}
                            </Button>
                        </DialogFooter>
                    </form>
                </DialogContent>
            </Dialog>

            {/* Confirmation Dialogs */}
            <ConfirmDialog
                open={confirmAction === 'close'}
                onOpenChange={(open) => !open && setConfirmAction(null)}
                title="Close this drop now?"
                description="Customers can’t start new orders. Anyone already at the payment page can still finish paying."
                confirmLabel="Close the drop"
                destructive
                onConfirm={() =>
                    router.post(`/admin/drops/${drop.id}/close`, {}, { onFinish: () => setConfirmAction(null) })
                }
            />
            <ConfirmDialog
                open={confirmAction === 'duplicate'}
                onOpenChange={(open) => !open && setConfirmAction(null)}
                title="Duplicate this drop?"
                description="Makes a draft a week later with the same products, prices and delivery fee. Check the times and stock before publishing it."
                confirmLabel="Duplicate"
                onConfirm={() =>
                    router.post(`/admin/drops/${drop.id}/duplicate`, {}, { onFinish: () => setConfirmAction(null) })
                }
            />
            <ConfirmDialog
                open={confirmAction === 'delete'}
                onOpenChange={(open) => !open && setConfirmAction(null)}
                title={`Delete ${drop.name}?`}
                description="This removes the draft drop permanently."
                confirmLabel="Delete"
                destructive
                onConfirm={() => router.delete(`/admin/drops/${drop.id}`, { onFinish: () => setConfirmAction(null) })}
            />
            <ConfirmDialog
                open={confirmAction === 'enableEarly'}
                onOpenChange={(open) => !open && setConfirmAction(null)}
                title="Turn on early access?"
                description="Anyone with the link can order from this drop’s stock before it is public. Keep the drop unpublished until you want everyone to see it."
                confirmLabel="Turn on"
                onConfirm={() =>
                    router.post(
                        `/admin/drops/${drop.id}/early-access`,
                        { new_link: false },
                        { onFinish: () => setConfirmAction(null) },
                    )
                }
            />
            <ConfirmDialog
                open={confirmAction === 'replaceEarly'}
                onOpenChange={(open) => !open && setConfirmAction(null)}
                title="Replace the early access link?"
                description="The current link stops working straight away. Orders already placed stand."
                confirmLabel="Replace the link"
                onConfirm={() =>
                    router.post(
                        `/admin/drops/${drop.id}/early-access`,
                        { new_link: true },
                        { onFinish: () => setConfirmAction(null) },
                    )
                }
            />
            <ConfirmDialog
                open={confirmAction === 'disableEarly'}
                onOpenChange={(open) => !open && setConfirmAction(null)}
                title="Turn off early access?"
                description="The link stops working. Orders already placed stand."
                confirmLabel="Turn off"
                onConfirm={() =>
                    router.delete(`/admin/drops/${drop.id}/early-access`, {
                        onFinish: () => setConfirmAction(null),
                    })
                }
            />
        </AdminLayout>
    );
}
