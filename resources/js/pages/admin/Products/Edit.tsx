import { type FormEvent } from 'react';
import { Link, useForm } from '@inertiajs/react';
import { ArrowLeft, Plus, Trash2 } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input, Select, Textarea } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { AdminLayout } from '@/layouts/AdminLayout';

interface ComponentOption {
    id: number;
    name: string;
}

interface TypeOption {
    value: string;
    label: string;
}

interface ProductsEditProps {
    product: {
        id: number;
        slug: string;
        name: string;
        description: string;
        productType: string;
        typeLabel: string;
        sort: number;
        boxDetails: {
            weightKg: number;
            bestFor: string;
            freezerGuidance: string;
            contents: string[];
        } | null;
        bundleComponentId: number | null;
        bundleUnits: number;
    };
    components: ComponentOption[];
    typeOptions: TypeOption[];
}

export default function ProductsEdit({ product, components, typeOptions }: ProductsEditProps) {
    const form = useForm({
        name: product.name,
        slug: product.slug,
        product_type: product.productType,
        sort: String(product.sort),
        description: product.description,
        weight_kg: product.boxDetails ? String(product.boxDetails.weightKg) : '',
        best_for: product.boxDetails?.bestFor ?? '',
        freezer_guidance: product.boxDetails?.freezerGuidance ?? '',
        contents: product.boxDetails?.contents ?? [],
        bundle_component_id: product.bundleComponentId ? String(product.bundleComponentId) : '',
        bundle_units: String(product.bundleUnits ?? 1),
    });

    function submit(event: FormEvent) {
        event.preventDefault();
        form.transform((data) => ({
            ...data,
            sort: data.sort === '' ? 0 : Number.parseInt(data.sort, 10),
            weight_kg: data.weight_kg === '' ? null : Number.parseInt(data.weight_kg, 10),
            bundle_component_id: data.bundle_component_id === '' ? null : Number.parseInt(data.bundle_component_id, 10),
            bundle_units: data.bundle_units === '' ? null : Number.parseInt(data.bundle_units, 10),
        }));
        form.patch(`/admin/products/${product.id}`);
    }

    const isBox = product.productType === 'box';
    const isDelivery = product.productType === 'delivery';

    return (
        <AdminLayout
            title={product.name}
            subtitle={product.typeLabel}
            actions={
                <Button variant="outline" asChild>
                    <Link href="/admin/products">
                        <ArrowLeft className="size-4" />
                        Products
                    </Link>
                </Button>
            }
        >
            <form onSubmit={submit} className="space-y-6">
                <Card>
                    <CardContent className="grid gap-4 pt-6 sm:grid-cols-2">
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

                        <div className="space-y-1.5">
                            <Label htmlFor="slug">Slug</Label>
                            <Input id="slug" value={product.slug} disabled />
                            <p className="text-xs text-muted-foreground">
                                The site’s code refers to products by this, so it can’t change once created.
                            </p>
                        </div>

                        <div className="space-y-1.5">
                            <Label htmlFor="product_type">Type</Label>
                            <Select id="product_type" value={product.productType} disabled>
                                {typeOptions.map((opt) => (
                                    <option key={opt.value} value={opt.value}>
                                        {opt.label}
                                    </option>
                                ))}
                            </Select>
                        </div>

                        <div className="space-y-1.5">
                            <Label htmlFor="sort">Order on the site</Label>
                            <Input
                                id="sort"
                                type="number"
                                value={form.data.sort}
                                onChange={(e) => form.setData('sort', e.target.value)}
                            />
                            {form.errors.sort && <p className="text-xs text-destructive">{form.errors.sort}</p>}
                        </div>

                        <div className="space-y-1.5 sm:col-span-2">
                            <Label htmlFor="description">Description</Label>
                            <Textarea
                                id="description"
                                rows={2}
                                value={form.data.description}
                                onChange={(e) => form.setData('description', e.target.value)}
                                required
                            />
                            {form.errors.description && (
                                <p className="text-xs text-destructive">{form.errors.description}</p>
                            )}
                        </div>
                    </CardContent>
                </Card>

                {isBox && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Box details</CardTitle>
                        </CardHeader>
                        <CardContent className="grid gap-4 sm:grid-cols-2">
                            <div className="space-y-1.5">
                                <Label htmlFor="weight_kg">Weight (kg)</Label>
                                <Input
                                    id="weight_kg"
                                    type="number"
                                    min="1"
                                    value={form.data.weight_kg}
                                    onChange={(e) => form.setData('weight_kg', e.target.value)}
                                    required
                                />
                            </div>
                            <div className="space-y-1.5">
                                <Label htmlFor="best_for">Best for</Label>
                                <Input
                                    id="best_for"
                                    value={form.data.best_for}
                                    onChange={(e) => form.setData('best_for', e.target.value)}
                                    required
                                />
                            </div>
                            <div className="space-y-1.5 sm:col-span-2">
                                <Label htmlFor="freezer_guidance">Freezer guidance</Label>
                                <Input
                                    id="freezer_guidance"
                                    value={form.data.freezer_guidance}
                                    onChange={(e) => form.setData('freezer_guidance', e.target.value)}
                                    required
                                />
                            </div>
                            <div className="space-y-2 sm:col-span-2">
                                <div className="flex items-center justify-between">
                                    <Label>What’s in it</Label>
                                    <Button
                                        type="button"
                                        variant="outline"
                                        size="sm"
                                        onClick={() => form.setData('contents', [...form.data.contents, ''])}
                                    >
                                        <Plus className="size-3.5" />
                                        Add a line
                                    </Button>
                                </div>
                                <div className="space-y-2">
                                    {form.data.contents.map((line, idx) => (
                                        <div key={idx} className="flex items-center gap-2">
                                            <Input
                                                value={line}
                                                onChange={(e) => {
                                                    const next = [...form.data.contents];
                                                    next[idx] = e.target.value;
                                                    form.setData('contents', next);
                                                }}
                                                required
                                            />
                                            <Button
                                                type="button"
                                                variant="ghost"
                                                size="icon"
                                                onClick={() =>
                                                    form.setData(
                                                        'contents',
                                                        form.data.contents.filter((_, i) => i !== idx),
                                                    )
                                                }
                                            >
                                                <Trash2 className="size-4 text-destructive" />
                                            </Button>
                                        </div>
                                    ))}
                                </div>
                            </div>
                        </CardContent>
                    </Card>
                )}

                {!isDelivery && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Bundle</CardTitle>
                            <CardDescription>
                                A bundle is sold as several of another product, like the 10kg box (two 5kg boxes) or a
                                5kg mince pack (ten 500g packs). It uses that product’s stock, so they can never be
                                oversold together. Leave empty for a product with stock of its own.
                            </CardDescription>
                        </CardHeader>
                        <CardContent className="grid gap-4 sm:grid-cols-2">
                            <div className="space-y-1.5">
                                <Label htmlFor="bundle_component_id">Bundle of</Label>
                                <Select
                                    id="bundle_component_id"
                                    value={form.data.bundle_component_id}
                                    onChange={(e) => form.setData('bundle_component_id', e.target.value)}
                                >
                                    <option value="">Not a bundle</option>
                                    {components.map((comp) => (
                                        <option key={comp.id} value={comp.id}>
                                            {comp.name}
                                        </option>
                                    ))}
                                </Select>
                                {form.errors.bundle_component_id && (
                                    <p className="text-xs text-destructive">{form.errors.bundle_component_id}</p>
                                )}
                            </div>
                            {form.data.bundle_component_id !== '' && (
                                <div className="space-y-1.5">
                                    <Label htmlFor="bundle_units">How many each one uses</Label>
                                    <Input
                                        id="bundle_units"
                                        type="number"
                                        min="1"
                                        value={form.data.bundle_units}
                                        onChange={(e) => form.setData('bundle_units', e.target.value)}
                                    />
                                    {form.errors.bundle_units && (
                                        <p className="text-xs text-destructive">{form.errors.bundle_units}</p>
                                    )}
                                </div>
                            )}
                        </CardContent>
                    </Card>
                )}

                <div className="flex items-center gap-3">
                    <Button type="submit" disabled={form.processing}>
                        {form.processing ? 'Saving…' : 'Save changes'}
                    </Button>
                </div>
            </form>
        </AdminLayout>
    );
}
