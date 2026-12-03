import { useState, type FormEvent } from 'react';
import { Link, router, useForm } from '@inertiajs/react';
import { Ban, Download, Pencil, Search, Send, Upload } from 'lucide-react';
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
import type { Paginator } from '@/types/admin';

interface SubscriberRow {
    id: number;
    firstName: string | null;
    phone: string;
    phoneFormatted: string;
    postcode: string | null;
    consentedAt: string;
    consentSource: string;
    adLabel: string | null;
    adSource: string | null;
    isSubscribed: boolean;
    confirmationStatus: string | null;
    confirmationStatusLabel: string | null;
    confirmationStatusColor: string | null;
    canBeSentConfirmation: boolean;
}

interface SubscribersIndexProps {
    subscribers: Paginator<SubscriberRow>;
    inQuietHours: boolean;
    confirmationBody: string;
    confirmationSegmentCostCents: number;
    filters: {
        search: string;
        fromMetaAds: string;
        optedOut: string;
    };
}

export default function SubscribersIndex({
    subscribers,
    inQuietHours,
    confirmationBody,
    filters,
}: SubscribersIndexProps) {
    const [search, setSearch] = useState(filters.search);
    const [selectedIds, setSelectedIds] = useState<number[]>([]);
    const [importOpen, setImportOpen] = useState(false);
    const [optOutTarget, setOptOutTarget] = useState<SubscriberRow | null>(null);
    const [confirmOneTarget, setConfirmOneTarget] = useState<SubscriberRow | null>(null);
    const [bulkConfirmOpen, setBulkConfirmOpen] = useState(false);

    const importForm = useForm<{ file: File | null }>({
        file: null,
    });

    function navigateFilters(next: { search?: string; fromMetaAds?: string; optedOut?: string }) {
        const s = next.search !== undefined ? next.search : search;
        const meta = next.fromMetaAds !== undefined ? next.fromMetaAds : filters.fromMetaAds;
        const opted = next.optedOut !== undefined ? next.optedOut : filters.optedOut;
        router.get(
            '/admin/subscribers',
            {
                search: s || undefined,
                from_meta_ads: meta !== 'all' ? meta : undefined,
                opted_out: opted !== 'all' ? opted : undefined,
            },
            { preserveState: true, replace: true },
        );
    }

    function handleSearch(event: FormEvent) {
        event.preventDefault();
        navigateFilters({ search });
    }

    function submitImport(event: FormEvent) {
        event.preventDefault();
        importForm.post('/admin/subscribers/import', {
            forceFormData: true,
            onSuccess: () => {
                setImportOpen(false);
                importForm.reset();
            },
        });
    }

    const allIds = subscribers.data.map((s) => s.id);
    const allSelected = allIds.length > 0 && allIds.every((id) => selectedIds.includes(id));

    return (
        <AdminLayout
            title="Subscribers"
            subtitle="People on the wait list for beef drop texts."
            actions={
                <div className="flex flex-wrap items-center gap-2">
                    <Button variant="outline" onClick={() => setImportOpen(true)}>
                        <Upload className="size-4" />
                        Import Klaviyo CSV
                    </Button>
                    <Button variant="outline" asChild>
                        <a href="/admin/subscribers/export">
                            <Download className="size-4" />
                            Download CSV
                        </a>
                    </Button>
                </div>
            }
        >
            <div className="space-y-4">
                <form onSubmit={handleSearch} className="flex flex-wrap items-center gap-2.5">
                    <div className="relative min-w-56 flex-1 sm:max-w-xs">
                        <Search className="pointer-events-none absolute left-3 top-2.5 size-4 text-muted-foreground" />
                        <Input
                            type="search"
                            placeholder="Search name, mobile, postcode…"
                            value={search}
                            onChange={(e) => setSearch(e.target.value)}
                            className="pl-9"
                        />
                    </div>
                    <Select
                        value={filters.fromMetaAds}
                        onChange={(e) => navigateFilters({ fromMetaAds: e.target.value })}
                        className="w-40"
                        aria-label="Filter Meta ads"
                    >
                        <option value="all">Meta ads: All</option>
                        <option value="yes">From Meta ads</option>
                        <option value="no">Not from Meta ads</option>
                    </Select>
                    <Select
                        value={filters.optedOut}
                        onChange={(e) => navigateFilters({ optedOut: e.target.value })}
                        className="w-40"
                        aria-label="Filter opt-out status"
                    >
                        <option value="all">Status: All</option>
                        <option value="no">Subscribed</option>
                        <option value="yes">Opted out</option>
                    </Select>
                    <Button type="submit" variant="outline">
                        Search
                    </Button>
                </form>

                {selectedIds.length > 0 && (
                    <div className="flex items-center justify-between rounded-xl border border-primary/30 bg-primary/5 px-4 py-2.5 text-sm">
                        <span>
                            {selectedIds.length} {selectedIds.length === 1 ? 'subscriber' : 'subscribers'} selected
                        </span>
                        <Button size="sm" variant="outline" onClick={() => setBulkConfirmOpen(true)}>
                            <Send className="size-4" />
                            Send confirmation text
                        </Button>
                    </div>
                )}

                <Card>
                    <CardContent className="p-0">
                        {subscribers.data.length === 0 ? (
                            <p className="p-10 text-center text-sm text-muted-foreground">No subscribers match that.</p>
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
                                                aria-label="Select all subscribers"
                                            />
                                        </TableHead>
                                        <TableHead>Name</TableHead>
                                        <TableHead>Mobile</TableHead>
                                        <TableHead>Postcode</TableHead>
                                        <TableHead>Joined</TableHead>
                                        <TableHead>Ad</TableHead>
                                        <TableHead>Status</TableHead>
                                        <TableHead>Confirmation</TableHead>
                                        <TableHead className="text-right">Actions</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {subscribers.data.map((sub) => (
                                        <TableRow key={sub.id}>
                                            <TableCell>
                                                <Checkbox
                                                    checked={selectedIds.includes(sub.id)}
                                                    onCheckedChange={(checked) =>
                                                        setSelectedIds((prev) =>
                                                            checked === true
                                                                ? [...prev, sub.id]
                                                                : prev.filter((id) => id !== sub.id),
                                                        )
                                                    }
                                                    aria-label={`Select ${sub.phoneFormatted}`}
                                                />
                                            </TableCell>
                                            <TableCell className="font-medium">
                                                <Link
                                                    href={`/admin/subscribers/${sub.id}/edit`}
                                                    className="hover:underline"
                                                >
                                                    {sub.firstName ?? '—'}
                                                </Link>
                                            </TableCell>
                                            <TableCell className="whitespace-nowrap text-sm">
                                                {sub.phoneFormatted}
                                            </TableCell>
                                            <TableCell className="text-muted-foreground">
                                                {sub.postcode ?? '—'}
                                            </TableCell>
                                            <TableCell className="whitespace-nowrap text-xs text-muted-foreground">
                                                {sub.consentedAt}
                                            </TableCell>
                                            <TableCell className="text-xs text-muted-foreground">
                                                {sub.adLabel ? (
                                                    <div>
                                                        <div>{sub.adLabel}</div>
                                                        {sub.adSource && (
                                                            <div className="text-[11px]">{sub.adSource}</div>
                                                        )}
                                                    </div>
                                                ) : (
                                                    '—'
                                                )}
                                            </TableCell>
                                            <TableCell>
                                                <Badge variant={sub.isSubscribed ? 'success' : 'gray'}>
                                                    {sub.isSubscribed ? 'Subscribed' : 'Opted out'}
                                                </Badge>
                                            </TableCell>
                                            <TableCell>
                                                {sub.confirmationStatusLabel ? (
                                                    <StatusBadge
                                                        color={sub.confirmationStatusColor ?? 'gray'}
                                                        label={sub.confirmationStatusLabel}
                                                    />
                                                ) : (
                                                    <span className="text-xs text-muted-foreground">Not sent</span>
                                                )}
                                            </TableCell>
                                            <TableCell className="text-right">
                                                <div className="flex flex-wrap justify-end gap-1.5">
                                                    {sub.canBeSentConfirmation && (
                                                        <Button
                                                            variant="ghost"
                                                            size="sm"
                                                            onClick={() => setConfirmOneTarget(sub)}
                                                            title="Send confirmation text"
                                                        >
                                                            <Send className="size-3.5" />
                                                        </Button>
                                                    )}
                                                    <Button variant="outline" size="sm" asChild>
                                                        <Link href={`/admin/subscribers/${sub.id}/edit`}>
                                                            <Pencil className="size-3.5" />
                                                            Edit
                                                        </Link>
                                                    </Button>
                                                    {sub.isSubscribed && (
                                                        <Button
                                                            variant="ghost"
                                                            size="sm"
                                                            onClick={() => setOptOutTarget(sub)}
                                                            title="Opt out"
                                                        >
                                                            <Ban className="size-3.5 text-destructive" />
                                                        </Button>
                                                    )}
                                                </div>
                                            </TableCell>
                                        </TableRow>
                                    ))}
                                </TableBody>
                            </Table>
                        )}
                        <Pagination paginator={subscribers} />
                    </CardContent>
                </Card>
            </div>

            {/* Klaviyo CSV Import modal */}
            <Dialog open={importOpen} onOpenChange={setImportOpen}>
                <DialogContent>
                    <DialogHeader>
                        <DialogTitle>Import subscribers from Klaviyo</DialogTitle>
                        <DialogDescription>
                            Upload a Klaviyo CSV export. Only rows with SMS consent are imported; existing numbers are
                            skipped.
                        </DialogDescription>
                    </DialogHeader>
                    <form onSubmit={submitImport} className="space-y-4">
                        <div className="space-y-1.5">
                            <Label htmlFor="csv_file">CSV file</Label>
                            <Input
                                id="csv_file"
                                type="file"
                                accept=".csv,text/csv"
                                onChange={(e) => importForm.setData('file', e.target.files?.[0] ?? null)}
                                required
                            />
                            {importForm.errors.file && (
                                <p className="text-xs text-destructive">{importForm.errors.file}</p>
                            )}
                        </div>
                        <DialogFooter>
                            <Button type="button" variant="outline" onClick={() => setImportOpen(false)}>
                                Cancel
                            </Button>
                            <Button type="submit" disabled={importForm.processing || !importForm.data.file}>
                                {importForm.processing ? 'Importing…' : 'Import'}
                            </Button>
                        </DialogFooter>
                    </form>
                </DialogContent>
            </Dialog>

            {/* Opt out confirm */}
            <ConfirmDialog
                open={optOutTarget !== null}
                onOpenChange={(open) => !open && setOptOutTarget(null)}
                title="Stop texting this person?"
                description="They won’t get any more broadcasts. To start again, they need to text START to the shop’s number from their phone, which records their consent again."
                confirmLabel="Opt them out"
                destructive
                onConfirm={() => {
                    if (optOutTarget) {
                        router.post(
                            `/admin/subscribers/${optOutTarget.id}/opt-out`,
                            {},
                            {
                                onFinish: () => setOptOutTarget(null),
                            },
                        );
                    }
                }}
            />

            {/* Single confirmation text */}
            <ConfirmDialog
                open={confirmOneTarget !== null}
                onOpenChange={(open) => !open && setConfirmOneTarget(null)}
                title="Send the confirmation text?"
                description={`They’ll get this text${inQuietHours ? ' after 8am' : ''}: ${confirmationBody}`}
                confirmLabel="Send text"
                onConfirm={() => {
                    if (confirmOneTarget) {
                        router.post(
                            `/admin/subscribers/${confirmOneTarget.id}/confirmation`,
                            {},
                            {
                                onFinish: () => setConfirmOneTarget(null),
                            },
                        );
                    }
                }}
            />

            {/* Bulk confirmation text */}
            <ConfirmDialog
                open={bulkConfirmOpen}
                onOpenChange={setBulkConfirmOpen}
                title="Send the confirmation text?"
                description={`Anyone selected who is opted out or already has one is left out. They’ll get this text${inQuietHours ? ' after 8am' : ''}: ${confirmationBody}`}
                confirmLabel="Send texts"
                onConfirm={() => {
                    router.post(
                        '/admin/subscribers/confirmations',
                        { subscriber_ids: selectedIds },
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
