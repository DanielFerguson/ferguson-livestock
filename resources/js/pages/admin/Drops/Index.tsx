import { useState } from 'react';
import { Link, router } from '@inertiajs/react';
import { ClipboardCheck, Copy, Lock, Megaphone, Pencil, Plus } from 'lucide-react';
import { ConfirmDialog } from '@/components/admin/ConfirmDialog';
import { StatusBadge } from '@/components/admin/StatusBadge';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { AdminLayout } from '@/layouts/AdminLayout';

interface DropListRow {
    id: number;
    name: string;
    opensAt: string;
    status: string;
    statusLabel: string;
    statusColor: string;
    isOpen: boolean;
    preflightLabel: string;
    preflightColor: string;
}

interface DropsIndexProps {
    drops: DropListRow[];
}

export default function DropsIndex({ drops }: DropsIndexProps) {
    const [closingDrop, setClosingDrop] = useState<DropListRow | null>(null);
    const [duplicatingDrop, setDuplicatingDrop] = useState<DropListRow | null>(null);

    return (
        <AdminLayout
            title="Drops"
            subtitle="Beef drop dates, stock allocations, and Stripe pricing."
            actions={
                <Button asChild>
                    <Link href="/admin/drops/create">
                        <Plus className="size-4" />
                        New drop
                    </Link>
                </Button>
            }
        >
            <Card>
                <CardContent className="p-0">
                    {drops.length === 0 ? (
                        <div className="p-10 text-center text-sm text-muted-foreground">
                            No drops created yet. Create your first drop to begin.
                        </div>
                    ) : (
                        <Table>
                            <TableHeader>
                                <TableRow>
                                    <TableHead>Name</TableHead>
                                    <TableHead>Opens</TableHead>
                                    <TableHead>Status</TableHead>
                                    <TableHead>Pre-flight</TableHead>
                                    <TableHead className="text-right">Actions</TableHead>
                                </TableRow>
                            </TableHeader>
                            <TableBody>
                                {drops.map((drop) => (
                                    <TableRow key={drop.id}>
                                        <TableCell className="font-medium">
                                            <Link href={`/admin/drops/${drop.id}/edit`} className="hover:underline">
                                                {drop.name}
                                            </Link>
                                        </TableCell>
                                        <TableCell className="text-muted-foreground">{drop.opensAt}</TableCell>
                                        <TableCell>
                                            <StatusBadge color={drop.statusColor} label={drop.statusLabel} />
                                        </TableCell>
                                        <TableCell>
                                            <StatusBadge color={drop.preflightColor} label={drop.preflightLabel} />
                                        </TableCell>
                                        <TableCell className="text-right">
                                            <div className="flex flex-wrap justify-end gap-1.5">
                                                <Button variant="outline" size="sm" asChild>
                                                    <Link href={`/admin/drops/${drop.id}/edit`}>
                                                        <Pencil className="size-3.5" />
                                                        Edit
                                                    </Link>
                                                </Button>
                                                <Button
                                                    variant="ghost"
                                                    size="sm"
                                                    onClick={() => router.post(`/admin/drops/${drop.id}/preflight`)}
                                                    title="Run pre-flight check"
                                                >
                                                    <ClipboardCheck className="size-3.5" />
                                                </Button>
                                                <Button
                                                    variant="ghost"
                                                    size="sm"
                                                    onClick={() => router.post(`/admin/drops/${drop.id}/announce`)}
                                                    title="Announce by text"
                                                >
                                                    <Megaphone className="size-3.5" />
                                                </Button>
                                                <Button
                                                    variant="ghost"
                                                    size="sm"
                                                    onClick={() => setDuplicatingDrop(drop)}
                                                    title="Duplicate"
                                                >
                                                    <Copy className="size-3.5" />
                                                </Button>
                                                {drop.isOpen && (
                                                    <Button
                                                        variant="destructive"
                                                        size="sm"
                                                        onClick={() => setClosingDrop(drop)}
                                                    >
                                                        <Lock className="size-3.5" />
                                                        Close now
                                                    </Button>
                                                )}
                                            </div>
                                        </TableCell>
                                    </TableRow>
                                ))}
                            </TableBody>
                        </Table>
                    )}
                </CardContent>
            </Card>

            <ConfirmDialog
                open={closingDrop !== null}
                onOpenChange={(open) => {
                    if (!open) setClosingDrop(null);
                }}
                title="Close this drop now?"
                description="Customers can’t start new orders. Anyone already at the payment page can still finish paying."
                confirmLabel="Close the drop"
                destructive
                onConfirm={() => {
                    if (closingDrop) {
                        router.post(
                            `/admin/drops/${closingDrop.id}/close`,
                            {},
                            {
                                onFinish: () => setClosingDrop(null),
                            },
                        );
                    }
                }}
            />

            <ConfirmDialog
                open={duplicatingDrop !== null}
                onOpenChange={(open) => {
                    if (!open) setDuplicatingDrop(null);
                }}
                title="Duplicate this drop?"
                description="Makes a draft a week later with the same products, prices and delivery fee. Check the times and stock before publishing it."
                confirmLabel="Duplicate"
                onConfirm={() => {
                    if (duplicatingDrop) {
                        router.post(
                            `/admin/drops/${duplicatingDrop.id}/duplicate`,
                            {},
                            {
                                onFinish: () => setDuplicatingDrop(null),
                            },
                        );
                    }
                }}
            />
        </AdminLayout>
    );
}
