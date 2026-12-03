import { useState, type FormEvent } from 'react';
import { router } from '@inertiajs/react';
import { RotateCcw, Search } from 'lucide-react';
import { Pagination } from '@/components/admin/Pagination';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Input, Select } from '@/components/ui/input';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { AdminLayout } from '@/layouts/AdminLayout';
import type { Paginator } from '@/types/admin';

interface StripeEventRow {
    id: string;
    eventType: string;
    receivedAt: string;
    processed: boolean;
    outcome: string;
    attempts: number;
    lastError: string | null;
}

interface StripeEventsProps {
    events: Paginator<StripeEventRow>;
    filters: {
        search: string;
        processed: string;
    };
}

export default function StripeEventsIndex({ events, filters }: StripeEventsProps) {
    const [search, setSearch] = useState(filters.search);

    function applyFilters(nextSearch: string, nextProcessed: string) {
        router.get(
            '/admin/stripe-events',
            {
                search: nextSearch || undefined,
                processed: nextProcessed !== 'all' ? nextProcessed : undefined,
            },
            { preserveState: true, replace: true },
        );
    }

    function handleSearch(event: FormEvent) {
        event.preventDefault();
        applyFilters(search, filters.processed);
    }

    return (
        <AdminLayout title="Stripe events" subtitle="Webhook deliveries from Stripe, processing attempts, and retries.">
            <div className="space-y-4">
                <form onSubmit={handleSearch} className="flex flex-wrap items-center gap-2.5">
                    <div className="relative min-w-56 flex-1 sm:max-w-xs">
                        <Search className="pointer-events-none absolute left-3 top-2.5 size-4 text-muted-foreground" />
                        <Input
                            type="search"
                            placeholder="Search event ID or type…"
                            value={search}
                            onChange={(e) => setSearch(e.target.value)}
                            className="pl-9"
                        />
                    </div>
                    <Select
                        value={filters.processed}
                        onChange={(e) => applyFilters(search, e.target.value)}
                        className="w-40"
                        aria-label="Filter processed state"
                    >
                        <option value="all">All events</option>
                        <option value="done">Done</option>
                        <option value="failed">Not done</option>
                    </Select>
                    <Button type="submit" variant="outline">
                        Filter
                    </Button>
                </form>

                <Card>
                    <CardContent className="p-0">
                        {events.data.length === 0 ? (
                            <p className="p-10 text-center text-sm text-muted-foreground">No Stripe events match.</p>
                        ) : (
                            <Table>
                                <TableHeader>
                                    <TableRow>
                                        <TableHead>Event</TableHead>
                                        <TableHead>Type</TableHead>
                                        <TableHead>Received</TableHead>
                                        <TableHead>Outcome</TableHead>
                                        <TableHead>Error</TableHead>
                                        <TableHead className="text-right">Actions</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {events.data.map((ev) => (
                                        <TableRow key={ev.id}>
                                            <TableCell className="font-mono text-xs">{ev.id}</TableCell>
                                            <TableCell className="font-mono text-xs">{ev.eventType}</TableCell>
                                            <TableCell className="whitespace-nowrap text-xs text-muted-foreground">
                                                {ev.receivedAt}
                                            </TableCell>
                                            <TableCell>
                                                <Badge variant={ev.processed ? 'success' : 'warning'}>
                                                    {ev.outcome}
                                                </Badge>
                                            </TableCell>
                                            <TableCell className="max-w-sm whitespace-pre-wrap text-xs text-destructive">
                                                {ev.lastError ?? '—'}
                                            </TableCell>
                                            <TableCell className="text-right">
                                                {!ev.processed && (
                                                    <Button
                                                        variant="outline"
                                                        size="sm"
                                                        onClick={() =>
                                                            router.post(`/admin/stripe-events/${ev.id}/retry`)
                                                        }
                                                    >
                                                        <RotateCcw className="size-3.5" />
                                                        Try again
                                                    </Button>
                                                )}
                                            </TableCell>
                                        </TableRow>
                                    ))}
                                </TableBody>
                            </Table>
                        )}
                        <Pagination paginator={events} />
                    </CardContent>
                </Card>
            </div>
        </AdminLayout>
    );
}
