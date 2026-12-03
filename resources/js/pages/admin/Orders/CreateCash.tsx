import { useState, type FormEvent } from 'react';
import { Link, useForm } from '@inertiajs/react';
import { ArrowLeft, Plus, Trash2 } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input, Select } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Switch } from '@/components/ui/switch';
import { AdminLayout } from '@/layouts/AdminLayout';

interface CashDropOption {
    id: number;
    name: string;
    items: {
        id: number;
        productName: string;
        priceCents: number;
        priceFormatted: string;
        left: number;
        label: string;
    }[];
    deliveryFeeCents: number;
    deliveryDays: { value: string; label: string }[];
}

interface CreateCashProps {
    drops: CashDropOption[];
    defaultDropId: number | null;
}

function formatAud(cents: number): string {
    const abs = Math.abs(cents);
    const dollars = Math.floor(abs / 100);
    const rem = abs % 100;
    const formatted = dollars.toLocaleString('en-AU');
    return rem === 0 ? `$${formatted}` : `$${formatted}.${String(rem).padStart(2, '0')}`;
}

export default function CreateCash({ drops, defaultDropId }: CreateCashProps) {
    const initialDropId = defaultDropId ?? drops[0]?.id ?? 0;
    const initialDrop = drops.find((d) => d.id === initialDropId);

    const [lines, setLines] = useState<{ drop_item_id: string; quantity: number }[]>([
        {
            drop_item_id: initialDrop?.items[0] ? String(initialDrop.items[0].id) : '',
            quantity: 1,
        },
    ]);

    const form = useForm({
        drop_id: String(initialDropId),
        delivery_method: 'pickup',
        delivery_day: initialDrop?.deliveryDays[0]?.value ?? '',
        customer_name: '',
        phone: '',
        street: '',
        suburb: '',
        postcode: '',
        paid: false,
    });

    const activeDrop = drops.find((d) => String(d.id) === form.data.drop_id);
    const isDelivery = form.data.delivery_method === 'delivery';

    const itemsTotalCents = lines.reduce((sum, line) => {
        const item = activeDrop?.items.find((i) => String(i.id) === line.drop_item_id);
        return sum + (item ? item.priceCents * Math.max(0, line.quantity) : 0);
    }, 0);
    const totalCents = itemsTotalCents + (isDelivery ? (activeDrop?.deliveryFeeCents ?? 0) : 0);

    function handleDropChange(nextDropId: string) {
        const nextDrop = drops.find((d) => String(d.id) === nextDropId);
        form.setData((prev) => ({
            ...prev,
            drop_id: nextDropId,
            delivery_day: nextDrop?.deliveryDays[0]?.value ?? '',
        }));
        setLines([
            {
                drop_item_id: nextDrop?.items[0] ? String(nextDrop.items[0].id) : '',
                quantity: 1,
            },
        ]);
    }

    function submit(event: FormEvent) {
        event.preventDefault();
        form.transform((data) => ({
            ...data,
            drop_id: Number.parseInt(data.drop_id, 10),
            items: lines
                .filter((l) => l.drop_item_id !== '' && l.quantity > 0)
                .map((l) => ({
                    drop_item_id: Number.parseInt(l.drop_item_id, 10),
                    quantity: l.quantity,
                })),
            delivery_day: isDelivery ? data.delivery_day || null : null,
        }));
        form.post('/admin/orders');
    }

    return (
        <AdminLayout
            title="Record cash order"
            actions={
                <Button variant="outline" asChild>
                    <Link href="/admin/orders">
                        <ArrowLeft className="size-4" />
                        Orders
                    </Link>
                </Button>
            }
        >
            {drops.length === 0 ? (
                <Card>
                    <CardContent className="p-8 text-center text-sm text-muted-foreground">
                        No active or upcoming drops are available to record a cash order against.
                    </CardContent>
                </Card>
            ) : (
                <form onSubmit={submit} className="space-y-6">
                    <Card>
                        <CardHeader>
                            <CardTitle>Order</CardTitle>
                            <CardDescription>
                                For family and friends paying cash in person, never customers. It takes stock from the
                                drop like a website order, at the drop’s prices.
                            </CardDescription>
                        </CardHeader>
                        <CardContent className="space-y-4">
                            <div className="space-y-1.5">
                                <Label htmlFor="drop_id">Drop</Label>
                                <Select
                                    id="drop_id"
                                    value={form.data.drop_id}
                                    onChange={(e) => handleDropChange(e.target.value)}
                                    required
                                >
                                    {drops.map((d) => (
                                        <option key={d.id} value={d.id}>
                                            {d.name}
                                        </option>
                                    ))}
                                </Select>
                            </div>

                            <div className="space-y-2">
                                <div className="flex items-center justify-between">
                                    <Label>Items</Label>
                                    <Button
                                        type="button"
                                        variant="outline"
                                        size="sm"
                                        onClick={() =>
                                            setLines((prev) => [
                                                ...prev,
                                                {
                                                    drop_item_id: activeDrop?.items[0]
                                                        ? String(activeDrop.items[0].id)
                                                        : '',
                                                    quantity: 1,
                                                },
                                            ])
                                        }
                                    >
                                        <Plus className="size-3.5" />
                                        Add an item
                                    </Button>
                                </div>

                                <div className="space-y-2">
                                    {lines.map((line, idx) => (
                                        <div key={idx} className="grid gap-2 sm:grid-cols-12">
                                            <div className="sm:col-span-8">
                                                <Select
                                                    value={line.drop_item_id}
                                                    onChange={(e) => {
                                                        const next = [...lines];
                                                        next[idx] = { ...next[idx], drop_item_id: e.target.value };
                                                        setLines(next);
                                                    }}
                                                    required
                                                >
                                                    <option value="">Choose an item</option>
                                                    {activeDrop?.items.map((item) => (
                                                        <option key={item.id} value={item.id}>
                                                            {item.label}
                                                        </option>
                                                    ))}
                                                </Select>
                                            </div>
                                            <div className="flex items-center gap-2 sm:col-span-4">
                                                <Input
                                                    type="number"
                                                    min="1"
                                                    value={line.quantity}
                                                    onChange={(e) => {
                                                        const next = [...lines];
                                                        next[idx] = {
                                                            ...next[idx],
                                                            quantity: Number.parseInt(e.target.value || '1', 10),
                                                        };
                                                        setLines(next);
                                                    }}
                                                    required
                                                />
                                                {lines.length > 1 && (
                                                    <Button
                                                        type="button"
                                                        variant="ghost"
                                                        size="icon"
                                                        onClick={() =>
                                                            setLines((prev) => prev.filter((_, i) => i !== idx))
                                                        }
                                                    >
                                                        <Trash2 className="size-4 text-destructive" />
                                                    </Button>
                                                )}
                                            </div>
                                        </div>
                                    ))}
                                </div>
                            </div>

                            <div className="grid gap-4 sm:grid-cols-2">
                                <div className="space-y-1.5">
                                    <Label htmlFor="delivery_method">Pickup or delivery</Label>
                                    <Select
                                        id="delivery_method"
                                        value={form.data.delivery_method}
                                        onChange={(e) => form.setData('delivery_method', e.target.value)}
                                    >
                                        <option value="pickup">Farm pickup</option>
                                        <option value="delivery">Delivery</option>
                                    </Select>
                                </div>

                                {isDelivery && (
                                    <div className="space-y-1.5">
                                        <Label htmlFor="delivery_day">Delivery day</Label>
                                        <Select
                                            id="delivery_day"
                                            value={form.data.delivery_day}
                                            onChange={(e) => form.setData('delivery_day', e.target.value)}
                                            required={isDelivery}
                                        >
                                            <option value="">Choose a day</option>
                                            {activeDrop?.deliveryDays.map((day) => (
                                                <option key={day.value} value={day.value}>
                                                    {day.label}
                                                </option>
                                            ))}
                                        </Select>
                                        {form.errors.delivery_day && (
                                            <p className="text-xs text-destructive">{form.errors.delivery_day}</p>
                                        )}
                                    </div>
                                )}
                            </div>

                            <div className="flex items-start gap-3 rounded-lg border border-border p-3.5">
                                <Switch
                                    id="paid"
                                    checked={form.data.paid}
                                    onCheckedChange={(checked) => form.setData('paid', checked)}
                                />
                                <div className="space-y-0.5">
                                    <Label htmlFor="paid">Cash already paid</Label>
                                    <p className="text-xs text-muted-foreground">
                                        Leave off if they’ll pay at pickup or on delivery. The order shows as Cash owed
                                        until you mark it paid.
                                    </p>
                                </div>
                            </div>

                            <div className="rounded-lg bg-muted/60 px-4 py-3 text-sm font-semibold">
                                Total: {formatAud(totalCents)}
                            </div>
                        </CardContent>
                    </Card>

                    <Card>
                        <CardHeader>
                            <CardTitle>Who it’s for</CardTitle>
                        </CardHeader>
                        <CardContent className="grid gap-4 sm:grid-cols-2">
                            <div className="space-y-1.5">
                                <Label htmlFor="customer_name">Name</Label>
                                <Input
                                    id="customer_name"
                                    value={form.data.customer_name}
                                    onChange={(e) => form.setData('customer_name', e.target.value)}
                                    required
                                />
                                {form.errors.customer_name && (
                                    <p className="text-xs text-destructive">{form.errors.customer_name}</p>
                                )}
                            </div>

                            <div className="space-y-1.5">
                                <Label htmlFor="phone">Mobile</Label>
                                <Input
                                    id="phone"
                                    type="tel"
                                    value={form.data.phone}
                                    onChange={(e) => form.setData('phone', e.target.value)}
                                    required={isDelivery}
                                />
                            </div>

                            {isDelivery && (
                                <>
                                    <div className="space-y-1.5 sm:col-span-2">
                                        <Label htmlFor="street">Street address</Label>
                                        <Input
                                            id="street"
                                            value={form.data.street}
                                            onChange={(e) => form.setData('street', e.target.value)}
                                            required={isDelivery}
                                        />
                                    </div>
                                    <div className="space-y-1.5">
                                        <Label htmlFor="suburb">Suburb</Label>
                                        <Input
                                            id="suburb"
                                            value={form.data.suburb}
                                            onChange={(e) => form.setData('suburb', e.target.value)}
                                            required={isDelivery}
                                        />
                                    </div>
                                    <div className="space-y-1.5">
                                        <Label htmlFor="postcode">Postcode</Label>
                                        <Input
                                            id="postcode"
                                            maxLength={4}
                                            value={form.data.postcode}
                                            onChange={(e) => form.setData('postcode', e.target.value)}
                                            required={isDelivery}
                                        />
                                    </div>
                                </>
                            )}
                        </CardContent>
                    </Card>

                    <div className="flex items-center gap-3">
                        <Button type="submit" disabled={form.processing}>
                            {form.processing ? 'Recording…' : 'Record order'}
                        </Button>
                        <Button variant="outline" asChild>
                            <Link href="/admin/orders">Cancel</Link>
                        </Button>
                    </div>
                </form>
            )}
        </AdminLayout>
    );
}
