import { useState, type FormEvent } from 'react';
import { Link, router } from '@inertiajs/react';
import { Eye, Pencil, Plus, Search } from 'lucide-react';
import { Pagination } from '@/components/admin/Pagination';
import { StatusBadge } from '@/components/admin/StatusBadge';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { AdminLayout } from '@/layouts/AdminLayout';
import type { Paginator } from '@/types/admin';

interface BroadcastRow {
    id: number;
    body: string;
    status: string;
    statusLabel: string;
    statusColor: string;
    audienceLabel: string;
    whenLabel: string | null;
    messagesCount: number;
}

interface BroadcastsIndexProps {
    broadcasts: Paginator<BroadcastRow>;
    filters: { search: string };
}

export default function BroadcastsIndex({ broadcasts, filters }: BroadcastsIndexProps) {
    const [search, setSearch] = useState(filters.search);

    function handleSearch(event: FormEvent) {
        event.preventDefault();
        router.get('/admin/sms-broadcasts', { search: search || undefined }, { preserveState: true, replace: true });
    }

    return (
        <AdminLayout
            title="Broadcasts"
            subtitle="SMS campaigns to wait-list subscribers."
            actions={
                <Button asChild>
                    <Link href="/admin/sms-broadcasts/create">
                        <Plus className="size-4" />
                        New broadcast
                    </Link>
                </Button>
            }
        >
            <div className="space-y-4">
                <form onSubmit={handleSearch} className="flex flex-wrap items-center gap-2.5">
                    <div className="relative min-w-56 flex-1 sm:max-w-xs">
                        <Search className="pointer-events-none absolute left-3 top-2.5 size-4 text-muted-foreground" />
                        <Input
                            type="search"
                            placeholder="Search message…"
                            value={search}
                            onChange={(e) => setSearch(e.target.value)}
                            className="pl-9"
                        />
                    </div>
                    <Button type="submit" variant="outline">
                        Search
                    </Button>
                </form>

                <Card>
                    <CardContent className="p-0">
                        {broadcasts.data.length === 0 ? (
                            <p className="p-10 text-center text-sm text-muted-foreground">No broadcasts yet.</p>
                        ) : (
                            <Table>
                                <TableHeader>
                                    <TableRow>
                                        <TableHead>Message</TableHead>
                                        <TableHead>Status</TableHead>
                                        <TableHead>Audience</TableHead>
                                        <TableHead>When</TableHead>
                                        <TableHead className="text-right">Texts</TableHead>
                                        <TableHead className="text-right">Actions</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {broadcasts.data.map((row) => (
                                        <TableRow key={row.id}>
                                            <TableCell className="max-w-md">
                                                <Link
                                                    href={`/admin/sms-broadcasts/${row.id}`}
                                                    className="line-clamp-2 font-medium hover:underline"
                                                >
                                                    {row.body}
                                                </Link>
                                            </TableCell>
                                            <TableCell>
                                                <StatusBadge color={row.statusColor} label={row.statusLabel} />
                                            </TableCell>
                                            <TableCell className="text-sm text-muted-foreground">
                                                {row.audienceLabel}
                                            </TableCell>
                                            <TableCell className="whitespace-nowrap text-sm text-muted-foreground">
                                                {row.whenLabel ?? '—'}
                                            </TableCell>
                                            <TableCell className="text-right text-sm tabular-nums">
                                                {row.messagesCount}
                                            </TableCell>
                                            <TableCell className="text-right">
                                                <div className="flex justify-end gap-1.5">
                                                    <Button variant="outline" size="sm" asChild>
                                                        <Link href={`/admin/sms-broadcasts/${row.id}`}>
                                                            <Eye className="size-3.5" />
                                                            View
                                                        </Link>
                                                    </Button>
                                                    {(row.status === 'draft' || row.status === 'scheduled') && (
                                                        <Button variant="ghost" size="sm" asChild>
                                                            <Link href={`/admin/sms-broadcasts/${row.id}/edit`}>
                                                                <Pencil className="size-3.5" />
                                                            </Link>
                                                        </Button>
                                                    )}
                                                </div>
                                            </TableCell>
                                        </TableRow>
                                    ))}
                                </TableBody>
                            </Table>
                        )}
                        <Pagination paginator={broadcasts} />
                    </CardContent>
                </Card>
            </div>
        </AdminLayout>
    );
}
