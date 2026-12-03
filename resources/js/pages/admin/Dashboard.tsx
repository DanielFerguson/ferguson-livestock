import { Link, usePoll } from '@inertiajs/react';
import { Banknote, CalendarDays, Inbox, Plus, ShoppingBag, UserPlus, Users } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { AdminLayout } from '@/layouts/AdminLayout';
import { cn } from '@/lib/utils';

interface DropItemStatRow {
    id: number;
    productName: string;
    sold: number;
    givenAway: number;
    atCheckout: number;
    left: number | null;
    revenueCents: number;
    revenueFormatted: string;
}

interface DashboardProps {
    currentDropStats: {
        dropId: number | null;
        dropName: string | null;
        items: DropItemStatRow[];
    };
    textsOverview: {
        subscribed: number;
        attentionCount: number;
    };
    metaAdsOverview: {
        visible: boolean;
        signUps: number;
        signUpsLast30Days: number;
        dropName: string | null;
        signUpsBeforeDrop: number;
        ofWhomBought: number;
        orders: number;
        revenueCents: number;
        revenueFormatted: string;
    };
}

export default function Dashboard({ currentDropStats, textsOverview, metaAdsOverview }: DashboardProps) {
    usePoll(5000, { only: ['currentDropStats', 'textsOverview', 'metaAdsOverview'] });

    return (
        <AdminLayout title="Dashboard">
            <div className="space-y-6">
                {/* Current Drop Stats */}
                <Card>
                    <CardHeader className="flex flex-row items-center justify-between gap-4">
                        <div>
                            <CardTitle>{currentDropStats.dropName ?? 'No drop yet'}</CardTitle>
                            <CardDescription>
                                {currentDropStats.dropId
                                    ? 'How the current drop is selling, item by item.'
                                    : 'Sales for the current drop show here.'}
                            </CardDescription>
                        </div>
                        {currentDropStats.dropId && (
                            <Button variant="outline" size="sm" asChild>
                                <Link href={`/admin/drops/${currentDropStats.dropId}/edit`}>Manage drop</Link>
                            </Button>
                        )}
                    </CardHeader>
                    <CardContent className="p-0">
                        {currentDropStats.dropId === null ? (
                            <div className="flex flex-col items-center justify-center gap-3 px-6 py-10 text-center">
                                <CalendarDays className="size-8 text-muted-foreground" />
                                <div className="space-y-1">
                                    <p className="text-sm font-medium">Sales for the current drop show here</p>
                                    <p className="text-sm text-muted-foreground">
                                        Create a drop to start taking orders.
                                    </p>
                                </div>
                                <Button asChild size="sm">
                                    <Link href="/admin/drops/create">
                                        <Plus className="size-4" />
                                        Create a drop
                                    </Link>
                                </Button>
                            </div>
                        ) : currentDropStats.items.length === 0 ? (
                            <p className="px-6 pb-6 text-sm text-muted-foreground">No items added to this drop yet.</p>
                        ) : (
                            <Table>
                                <TableHeader>
                                    <TableRow>
                                        <TableHead>Item</TableHead>
                                        <TableHead className="text-right">Sold</TableHead>
                                        <TableHead className="text-right">Given away</TableHead>
                                        <TableHead className="text-right">At checkout</TableHead>
                                        <TableHead className="text-right">Left</TableHead>
                                        <TableHead className="text-right">Revenue</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {currentDropStats.items.map((item) => (
                                        <TableRow key={item.id}>
                                            <TableCell className="font-medium">{item.productName}</TableCell>
                                            <TableCell className="text-right">{item.sold}</TableCell>
                                            <TableCell className="text-right">{item.givenAway}</TableCell>
                                            <TableCell className="text-right">{item.atCheckout}</TableCell>
                                            <TableCell className="text-right">
                                                {item.left === null ? '—' : item.left}
                                            </TableCell>
                                            <TableCell className="text-right font-medium">
                                                {item.revenueFormatted}
                                            </TableCell>
                                        </TableRow>
                                    ))}
                                </TableBody>
                            </Table>
                        )}
                    </CardContent>
                </Card>

                {/* Texts Overview */}
                <div className="grid gap-4 sm:grid-cols-2">
                    <Card>
                        <CardContent className="flex items-start justify-between p-6">
                            <div className="space-y-1">
                                <p className="text-sm font-medium text-muted-foreground">Subscribed</p>
                                <p className="text-3xl font-semibold tabular-nums">
                                    {textsOverview.subscribed.toLocaleString()}
                                </p>
                                <p className="text-xs text-muted-foreground">On the wait list for texts</p>
                            </div>
                            <Users className="size-5 text-muted-foreground" />
                        </CardContent>
                    </Card>

                    <Link href="/admin/conversations" className="block transition-opacity hover:opacity-90">
                        <Card
                            className={cn(
                                textsOverview.attentionCount > 0 && 'border-amber-300 dark:border-amber-500/40',
                            )}
                        >
                            <CardContent className="flex items-start justify-between p-6">
                                <div className="space-y-1">
                                    <p className="text-sm font-medium text-muted-foreground">Need attention</p>
                                    <p
                                        className={cn(
                                            'text-3xl font-semibold tabular-nums',
                                            textsOverview.attentionCount > 0 && 'text-amber-700 dark:text-amber-300',
                                        )}
                                    >
                                        {textsOverview.attentionCount.toLocaleString()}
                                    </p>
                                    <p className="text-xs text-muted-foreground">Unread, or flagged to come back to</p>
                                </div>
                                <Inbox className="size-5 text-muted-foreground" />
                            </CardContent>
                        </Card>
                    </Link>
                </div>

                {/* Meta Ads Overview */}
                {metaAdsOverview.visible && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Meta ads</CardTitle>
                            <CardDescription>
                                From people who came through a link tagged utm_source=meta.
                            </CardDescription>
                        </CardHeader>
                        <CardContent>
                            <div className="grid gap-4 sm:grid-cols-3">
                                <div className="rounded-lg border border-border p-4">
                                    <div className="flex items-center justify-between">
                                        <p className="text-xs font-medium text-muted-foreground">
                                            Wait-list sign-ups from ads
                                        </p>
                                        <UserPlus className="size-4 text-muted-foreground" />
                                    </div>
                                    <p className="mt-2 text-2xl font-semibold tabular-nums">
                                        {metaAdsOverview.signUps.toLocaleString()}
                                    </p>
                                    <p className="mt-1 text-xs text-muted-foreground">
                                        {metaAdsOverview.signUpsLast30Days.toLocaleString()} in the last 30 days
                                    </p>
                                </div>

                                {metaAdsOverview.dropName && (
                                    <>
                                        <div className="rounded-lg border border-border p-4">
                                            <div className="flex items-center justify-between">
                                                <p className="text-xs font-medium text-muted-foreground">
                                                    Ad sign-ups who bought
                                                </p>
                                                <ShoppingBag className="size-4 text-muted-foreground" />
                                            </div>
                                            <p className="mt-2 text-2xl font-semibold tabular-nums">
                                                {metaAdsOverview.ofWhomBought.toLocaleString()} of{' '}
                                                {metaAdsOverview.signUpsBeforeDrop.toLocaleString()}
                                            </p>
                                            <p className="mt-1 text-xs text-muted-foreground">
                                                In {metaAdsOverview.dropName}, of those who joined before it opened
                                            </p>
                                        </div>

                                        <div className="rounded-lg border border-border p-4">
                                            <div className="flex items-center justify-between">
                                                <p className="text-xs font-medium text-muted-foreground">
                                                    Sales to ad customers
                                                </p>
                                                <Banknote className="size-4 text-muted-foreground" />
                                            </div>
                                            <p className="mt-2 text-2xl font-semibold tabular-nums">
                                                {metaAdsOverview.revenueFormatted}
                                            </p>
                                            <p className="mt-1 text-xs text-muted-foreground">
                                                {metaAdsOverview.orders}{' '}
                                                {metaAdsOverview.orders === 1 ? 'paid order' : 'paid orders'} in{' '}
                                                {metaAdsOverview.dropName}
                                            </p>
                                        </div>
                                    </>
                                )}
                            </div>
                        </CardContent>
                    </Card>
                )}
            </div>
        </AdminLayout>
    );
}
