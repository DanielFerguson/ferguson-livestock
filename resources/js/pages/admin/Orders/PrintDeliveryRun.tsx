import { Link } from '@inertiajs/react';
import { ArrowLeft, Download, Printer } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { AdminLayout } from '@/layouts/AdminLayout';

interface DeliveryRunOrder {
    id: number;
    reference: string;
    customerName: string | null;
    phoneReadable: string | null;
    line1?: string | null;
    line2?: string | null;
    city?: string | null;
    postalCode?: string | null;
    items: string;
    cashToCollect: string | null;
}

interface PrintDeliveryRunProps {
    drop: { id: number; name: string };
    deliveriesCount: number;
    deliveryGroups: { day: string; orders: DeliveryRunOrder[] }[];
    pickupsCount: number;
    pickups: DeliveryRunOrder[];
}

export default function PrintDeliveryRun({
    drop,
    deliveriesCount,
    deliveryGroups,
    pickupsCount,
    pickups,
}: PrintDeliveryRunProps) {
    return (
        <AdminLayout
            title={`Delivery run — ${drop.name}`}
            actions={
                <div className="no-print flex flex-wrap items-center gap-2">
                    <Button variant="outline" asChild>
                        <Link href="/admin/orders">
                            <ArrowLeft className="size-4" />
                            Orders
                        </Link>
                    </Button>
                    <Button variant="outline" asChild>
                        <a href={`/admin/orders/delivery-run/${drop.id}/csv`}>
                            <Download className="size-4" />
                            Download CSV
                        </a>
                    </Button>
                    <Button onClick={() => window.print()}>
                        <Printer className="size-4" />
                        Print
                    </Button>
                </div>
            }
        >
            <div className="space-y-6">
                <Card>
                    <CardHeader>
                        <CardTitle>Deliveries</CardTitle>
                        <CardDescription>
                            {deliveriesCount} {deliveriesCount === 1 ? 'order' : 'orders'}
                        </CardDescription>
                    </CardHeader>
                    <CardContent className="space-y-5">
                        {deliveryGroups.length === 0 ? (
                            <p className="text-sm text-muted-foreground">No paid deliveries yet.</p>
                        ) : (
                            deliveryGroups.map((group) => (
                                <div key={group.day}>
                                    <p className="mb-1 font-semibold">{group.day}</p>
                                    <div className="divide-y divide-border">
                                        {group.orders.map((order) => (
                                            <div
                                                key={order.id}
                                                className="grid gap-3 py-3 text-sm sm:grid-cols-3 break-inside-avoid"
                                            >
                                                <div>
                                                    <p className="font-semibold">{order.customerName}</p>
                                                    {order.phoneReadable && <p>{order.phoneReadable}</p>}
                                                    <p className="text-xs text-muted-foreground">{order.reference}</p>
                                                </div>
                                                <div>
                                                    <p>
                                                        {order.line1 ?? ''}
                                                        {order.line2 ? `, ${order.line2}` : ''}
                                                    </p>
                                                    <p>
                                                        <strong>{order.city ?? ''}</strong> {order.postalCode ?? ''}
                                                    </p>
                                                </div>
                                                <div>
                                                    <p>{order.items}</p>
                                                    {order.cashToCollect && (
                                                        <p className="font-semibold">
                                                            Collect {order.cashToCollect} cash
                                                        </p>
                                                    )}
                                                </div>
                                            </div>
                                        ))}
                                    </div>
                                </div>
                            ))
                        )}
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader>
                        <CardTitle>Farm pickups</CardTitle>
                        <CardDescription>
                            {pickupsCount} {pickupsCount === 1 ? 'order' : 'orders'}
                        </CardDescription>
                    </CardHeader>
                    <CardContent>
                        {pickups.length === 0 ? (
                            <p className="text-sm text-muted-foreground">No paid pickups yet.</p>
                        ) : (
                            <div className="divide-y divide-border">
                                {pickups.map((order) => (
                                    <div
                                        key={order.id}
                                        className="grid gap-3 py-3 text-sm sm:grid-cols-3 break-inside-avoid"
                                    >
                                        <div>
                                            <p className="font-semibold">{order.customerName}</p>
                                            {order.phoneReadable && <p>{order.phoneReadable}</p>}
                                            <p className="text-xs text-muted-foreground">{order.reference}</p>
                                        </div>
                                        <div className="sm:col-span-2">
                                            <p>{order.items}</p>
                                            {order.cashToCollect && (
                                                <p className="font-semibold">Collect {order.cashToCollect} cash</p>
                                            )}
                                        </div>
                                    </div>
                                ))}
                            </div>
                        )}
                    </CardContent>
                </Card>
            </div>
        </AdminLayout>
    );
}
