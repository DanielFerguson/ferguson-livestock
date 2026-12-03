import { useState, type FormEvent } from 'react';
import { Link, router } from '@inertiajs/react';
import { Banknote, CheckCircle2, Download, Eye, Printer, Search } from 'lucide-react';
import { ConfirmDialog } from '@/components/admin/ConfirmDialog';
import { Pagination } from '@/components/admin/Pagination';
import { StatusBadge } from '@/components/admin/StatusBadge';
import { Badge } from '@/components/ui/badge';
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
import { Input, Select } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { AdminLayout } from '@/layouts/AdminLayout';
import { cn } from '@/lib/utils';
import type { Paginator } from '@/types/admin';

interface OrderRow {
    id: number;
    reference: string;
    createdAt: string;
    status: string;
    statusLabel: string;
    statusColor: string;
    customerName: string | null;
    customerNote: string | null;
    deliverySummary: string;
    suburb: string | null;
    totalCents: number;
    totalFormatted: string;
    refundedFormatted: string | null;
    canFulfill: boolean;
    isCashOwed: boolean;
}

interface OrdersIndexProps {
    orders: Paginator<OrderRow>;
    tabs: {
        active: string;
        counts: {
            toPickUp: number;
            toDeliver: number;
            cashOwed: number;
        };
    };
    drops: { id: number; name: string }[];
    featuredDropId: number | null;
    deliveryDays: { value: string; label: string }[];
    filters: {
        tab: string;
        search: string;
        dropId: number | null;
        deliveryMethod: string | null;
        deliveryDay: string | null;
    };
}

export default function OrdersIndex({ orders, tabs, drops, featuredDropId, deliveryDays, filters }: OrdersIndexProps) {
    const [search, setSearch] = useState(filters.search);
    const [selectedIds, setSelectedIds] = useState<number[]>([]);
    const [runModal, setRunModal] = useState<null | 'print' | 'csv'>(null);
    const [runDropId, setRunDropId] = useState<string>(String(featuredDropId ?? drops[0]?.id ?? ''));
    const [bulkFulfillOpen, setBulkFulfillOpen] = useState(false);

    const tabItems = [
        { key: 'all', label: 'All' },
        { key: 'to-pick-up', label: 'To pick up', count: tabs.counts.toPickUp },
        { key: 'to-deliver', label: 'To deliver', count: tabs.counts.toDeliver },
        { key: 'fulfilled', label: 'Fulfilled' },
        { key: 'cash-owed', label: 'Cash owed', count: tabs.counts.cashOwed, warn: true },
        { key: 'not-paid', label: 'Not paid' },
    ];

    function navigateWithFilters(overrides: Partial<typeof filters> & { tab?: string }) {
        const next = {
            tab: overrides.tab ?? tabs.active,
            search: overrides.search !== undefined ? overrides.search : search,
            drop_id: overrides.dropId !== undefined ? overrides.dropId : filters.dropId,
            delivery_method: overrides.deliveryMethod !== undefined ? overrides.deliveryMethod : filters.deliveryMethod,
            delivery_day: overrides.deliveryDay !== undefined ? overrides.deliveryDay : filters.deliveryDay,
        };

        router.get(
            '/admin/orders',
            {
                tab: next.tab !== 'all' ? next.tab : undefined,
                search: next.search || undefined,
                drop_id: next.drop_id ?? undefined,
                delivery_method: next.delivery_method ?? undefined,
                delivery_day: next.delivery_day ?? undefined,
            },
            { preserveState: true, replace: true },
        );
    }

    function handleSearch(event: FormEvent) {
        event.preventDefault();
        navigateWithFilters({ search });
    }

    const allRowIds = orders.data.map((o) => o.id);
    const allSelected = allRowIds.length > 0 && allRowIds.every((id) => selectedIds.includes(id));

    function toggleSelectAll(checked: boolean) {
        setSelectedIds(checked ? allRowIds : []);
    }

    function toggleRow(id: number, checked: boolean) {
        setSelectedIds((prev) => (checked ? [...prev, id] : prev.filter((item) => item !== id)));
    }

    function handleRunConfirm(event: FormEvent) {
        event.preventDefault();
        if (!runDropId) return;
        if (runModal === 'print') {
            setRunModal(null);
            router.visit(`/admin/orders/delivery-run/${runDropId}`);
        } else if (runModal === 'csv') {
            setRunModal(null);
            window.location.href = `/admin/orders/delivery-run/${runDropId}/csv`;
        }
    }

    return (
        <AdminLayout
            title="Orders"
            actions={
                <div className="flex flex-wrap items-center gap-2">
                    <Button asChild>
                        <Link href="/admin/orders/create">
                            <Banknote className="size-4" />
                            Record cash order
                        </Link>
                    </Button>
                    <Button variant="outline" onClick={() => setRunModal('print')}>
                        <Printer className="size-4" />
                        Print delivery run
                    </Button>
                    <Button variant="outline" onClick={() => setRunModal('csv')}>
                        <Download className="size-4" />
                        Download delivery run
                    </Button>
                </div>
            }
        >
            <div className="space-y-4">
                {/* Tabs */}
                <div className="flex flex-wrap items-center gap-1.5 rounded-xl bg-muted p-1">
                    {tabItems.map((tab) => {
                        const active = tabs.active === tab.key;
                        return (
                            <button
                                key={tab.key}
                                type="button"
                                onClick={() => navigateWithFilters({ tab: tab.key })}
                                className={cn(
                                    'inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-sm font-medium transition-all cursor-pointer',
                                    active
                                        ? 'bg-background text-foreground shadow-xs'
                                        : 'text-muted-foreground hover:text-foreground',
                                )}
                            >
                                <span>{tab.label}</span>
                                {tab.count !== undefined && tab.count > 0 && (
                                    <Badge variant={tab.warn ? 'warning' : 'gray'} className="px-1.5 py-0 text-[11px]">
                                        {tab.count}
                                    </Badge>
                                )}
                            </button>
                        );
                    })}
                </div>

                {/* Filter bar */}
                <form onSubmit={handleSearch} className="flex flex-wrap items-center gap-2.5">
                    <div className="relative min-w-56 flex-1 sm:max-w-xs">
                        <Search className="pointer-events-none absolute left-3 top-2.5 size-4 text-muted-foreground" />
                        <Input
                            type="search"
                            placeholder="Search name, mobile, email, ref…"
                            value={search}
                            onChange={(e) => setSearch(e.target.value)}
                            className="pl-9"
                        />
                    </div>
                    <Select
                        value={filters.dropId ? String(filters.dropId) : ''}
                        onChange={(e) =>
                            navigateWithFilters({
                                dropId: e.target.value ? Number.parseInt(e.target.value, 10) : null,
                            })
                        }
                        className="w-44"
                        aria-label="Filter by drop"
                    >
                        <option value="">All drops</option>
                        {drops.map((d) => (
                            <option key={d.id} value={d.id}>
                                {d.name}
                            </option>
                        ))}
                    </Select>
                    <Select
                        value={filters.deliveryMethod ?? ''}
                        onChange={(e) =>
                            navigateWithFilters({
                                deliveryMethod: e.target.value || null,
                            })
                        }
                        className="w-40"
                        aria-label="Filter by delivery method"
                    >
                        <option value="">All methods</option>
                        <option value="delivery">Delivery</option>
                        <option value="pickup">Farm pickup</option>
                    </Select>
                    <Select
                        value={filters.deliveryDay ?? ''}
                        onChange={(e) =>
                            navigateWithFilters({
                                deliveryDay: e.target.value || null,
                            })
                        }
                        className="w-44"
                        aria-label="Filter by delivery day"
                    >
                        <option value="">All delivery days</option>
                        {deliveryDays.map((day) => (
                            <option key={day.value} value={day.value}>
                                {day.label}
                            </option>
                        ))}
                    </Select>
                    <Button type="submit" variant="outline">
                        Search
                    </Button>
                </form>

                {/* Bulk bar */}
                {selectedIds.length > 0 && (
                    <div className="flex items-center justify-between rounded-xl border border-primary/30 bg-primary/5 px-4 py-2.5 text-sm">
                        <span>
                            {selectedIds.length} {selectedIds.length === 1 ? 'order' : 'orders'} selected
                        </span>
                        <Button size="sm" onClick={() => setBulkFulfillOpen(true)}>
                            <CheckCircle2 className="size-4" />
                            Mark fulfilled
                        </Button>
                    </div>
                )}

                <Card>
                    <CardContent className="p-0">
                        {orders.data.length === 0 ? (
                            <p className="p-10 text-center text-sm text-muted-foreground">No orders match that.</p>
                        ) : (
                            <Table>
                                <TableHeader>
                                    <TableRow>
                                        <TableHead className="w-10">
                                            <Checkbox
                                                checked={allSelected}
                                                onCheckedChange={(checked) => toggleSelectAll(checked === true)}
                                                aria-label="Select all orders"
                                            />
                                        </TableHead>
                                        <TableHead>Order</TableHead>
                                        <TableHead>Customer</TableHead>
                                        <TableHead>Status</TableHead>
                                        <TableHead>Delivery</TableHead>
                                        <TableHead className="text-right">Total</TableHead>
                                        <TableHead className="text-right">Actions</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {orders.data.map((order) => (
                                        <TableRow key={order.id}>
                                            <TableCell>
                                                <Checkbox
                                                    checked={selectedIds.includes(order.id)}
                                                    onCheckedChange={(checked) => toggleRow(order.id, checked === true)}
                                                    aria-label={`Select ${order.reference}`}
                                                />
                                            </TableCell>
                                            <TableCell>
                                                <Link
                                                    href={`/admin/orders/${order.id}`}
                                                    className="font-mono text-sm font-semibold hover:underline"
                                                >
                                                    {order.reference}
                                                </Link>
                                                <p className="text-xs text-muted-foreground">{order.createdAt}</p>
                                            </TableCell>
                                            <TableCell>
                                                <div className="font-medium">{order.customerName ?? '—'}</div>
                                                {order.customerNote && (
                                                    <p className="text-xs text-muted-foreground">
                                                        {order.customerNote}
                                                    </p>
                                                )}
                                            </TableCell>
                                            <TableCell>
                                                <StatusBadge color={order.statusColor} label={order.statusLabel} />
                                            </TableCell>
                                            <TableCell className="text-sm text-muted-foreground">
                                                {order.deliverySummary}
                                            </TableCell>
                                            <TableCell className="text-right font-medium">
                                                <div>{order.totalFormatted}</div>
                                                {order.refundedFormatted && (
                                                    <p className="text-xs text-muted-foreground">
                                                        {order.refundedFormatted} refunded
                                                    </p>
                                                )}
                                            </TableCell>
                                            <TableCell className="text-right">
                                                <Button variant="outline" size="sm" asChild>
                                                    <Link href={`/admin/orders/${order.id}`}>
                                                        <Eye className="size-3.5" />
                                                        View
                                                    </Link>
                                                </Button>
                                            </TableCell>
                                        </TableRow>
                                    ))}
                                </TableBody>
                            </Table>
                        )}
                        <Pagination paginator={orders} />
                    </CardContent>
                </Card>
            </div>

            {/* Print / CSV delivery run drop picker */}
            <Dialog open={runModal !== null} onOpenChange={(open) => !open && setRunModal(null)}>
                <DialogContent>
                    <DialogHeader>
                        <DialogTitle>
                            {runModal === 'print' ? 'Print delivery run' : 'Download delivery run'}
                        </DialogTitle>
                        <DialogDescription>Choose which drop’s run sheet to open.</DialogDescription>
                    </DialogHeader>
                    <form onSubmit={handleRunConfirm} className="space-y-4">
                        <div className="space-y-1.5">
                            <Label htmlFor="run_drop_id">Drop</Label>
                            <Select
                                id="run_drop_id"
                                value={runDropId}
                                onChange={(e) => setRunDropId(e.target.value)}
                                required
                            >
                                {drops.map((d) => (
                                    <option key={d.id} value={d.id}>
                                        {d.name}
                                    </option>
                                ))}
                            </Select>
                        </div>
                        <DialogFooter>
                            <Button type="button" variant="outline" onClick={() => setRunModal(null)}>
                                Cancel
                            </Button>
                            <Button type="submit">{runModal === 'print' ? 'Open' : 'Download'}</Button>
                        </DialogFooter>
                    </form>
                </DialogContent>
            </Dialog>

            {/* Bulk fulfill confirm */}
            <ConfirmDialog
                open={bulkFulfillOpen}
                onOpenChange={setBulkFulfillOpen}
                title="Mark selected orders fulfilled?"
                description="Only paid orders change. Cash orders and orders still clearing are left as they are."
                confirmLabel="Mark fulfilled"
                onConfirm={() => {
                    router.post(
                        '/admin/orders/bulk-fulfill',
                        { order_ids: selectedIds },
                        {
                            onFinish: () => {
                                setBulkFulfillOpen(false);
                                setSelectedIds([]);
                            },
                        },
                    );
                }}
            />
        </AdminLayout>
    );
}
