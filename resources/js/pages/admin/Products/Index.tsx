import { useState, type FormEvent } from 'react';
import { Link, router } from '@inertiajs/react';
import { Pencil, Plus, Search } from 'lucide-react';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Input, Select } from '@/components/ui/input';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { AdminLayout } from '@/layouts/AdminLayout';

interface ProductRow {
    id: number;
    slug: string;
    name: string;
    description: string;
    productType: string;
    typeLabel: string;
    sort: number;
    bundleLabel: string | null;
    isBundle: boolean;
}

interface ProductsIndexProps {
    products: ProductRow[];
    filters: {
        search: string;
        bundle: string;
    };
}

export default function ProductsIndex({ products, filters }: ProductsIndexProps) {
    const [search, setSearch] = useState(filters.search);
    const [bundle, setBundle] = useState(filters.bundle);

    function applyFilters(nextSearch: string, nextBundle: string) {
        router.get(
            '/admin/products',
            {
                search: nextSearch || undefined,
                bundle: nextBundle !== 'all' ? nextBundle : undefined,
            },
            { preserveState: true, replace: true },
        );
    }

    function handleSearch(event: FormEvent) {
        event.preventDefault();
        applyFilters(search, bundle);
    }

    return (
        <AdminLayout
            title="Products"
            subtitle="Boxes, extras, delivery fees, and shared-stock bundles."
            actions={
                <Button asChild>
                    <Link href="/admin/products/create">
                        <Plus className="size-4" />
                        New product
                    </Link>
                </Button>
            }
        >
            <div className="space-y-4">
                <form onSubmit={handleSearch} className="flex flex-wrap items-center gap-3">
                    <div className="relative min-w-60 flex-1 sm:max-w-xs">
                        <Search className="pointer-events-none absolute left-3 top-2.5 size-4 text-muted-foreground" />
                        <Input
                            type="search"
                            placeholder="Search products…"
                            value={search}
                            onChange={(e) => setSearch(e.target.value)}
                            className="pl-9"
                        />
                    </div>
                    <Select
                        value={bundle}
                        onChange={(e) => {
                            setBundle(e.target.value);
                            applyFilters(search, e.target.value);
                        }}
                        className="w-44"
                        aria-label="Filter bundles"
                    >
                        <option value="all">All products</option>
                        <option value="bundles">Bundles only</option>
                        <option value="standalone">Standalone only</option>
                    </Select>
                    <Button type="submit" variant="outline">
                        Filter
                    </Button>
                </form>

                <Card>
                    <CardContent className="p-0">
                        {products.length === 0 ? (
                            <p className="p-8 text-center text-sm text-muted-foreground">No products match that.</p>
                        ) : (
                            <Table>
                                <TableHeader>
                                    <TableRow>
                                        <TableHead>Name</TableHead>
                                        <TableHead>Type</TableHead>
                                        <TableHead>Bundle</TableHead>
                                        <TableHead>Sort</TableHead>
                                        <TableHead className="text-right">Actions</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {products.map((product) => (
                                        <TableRow key={product.id}>
                                            <TableCell>
                                                <Link
                                                    href={`/admin/products/${product.id}/edit`}
                                                    className="font-medium hover:underline"
                                                >
                                                    {product.name}
                                                </Link>
                                                <p className="font-mono text-xs text-muted-foreground">
                                                    {product.slug}
                                                </p>
                                            </TableCell>
                                            <TableCell>
                                                <Badge variant="gray">{product.typeLabel}</Badge>
                                            </TableCell>
                                            <TableCell className="text-sm text-muted-foreground">
                                                {product.bundleLabel ?? '—'}
                                            </TableCell>
                                            <TableCell className="text-muted-foreground">{product.sort}</TableCell>
                                            <TableCell className="text-right">
                                                <Button variant="outline" size="sm" asChild>
                                                    <Link href={`/admin/products/${product.id}/edit`}>
                                                        <Pencil className="size-3.5" />
                                                        Edit
                                                    </Link>
                                                </Button>
                                            </TableCell>
                                        </TableRow>
                                    ))}
                                </TableBody>
                            </Table>
                        )}
                    </CardContent>
                </Card>
            </div>
        </AdminLayout>
    );
}
