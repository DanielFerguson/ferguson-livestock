import { type FormEvent } from 'react';
import { Link, useForm } from '@inertiajs/react';
import { ArrowLeft, Plus, Trash2 } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Switch } from '@/components/ui/switch';
import { AdminLayout } from '@/layouts/AdminLayout';

export default function DropsCreate() {
    const form = useForm({
        name: '',
        opens_at: '',
        closes_at: '',
        published: false,
        announced: false,
        delivery_days: [] as string[],
    });

    function submit(event: FormEvent) {
        event.preventDefault();
        form.post('/admin/drops');
    }

    function addDeliveryDay() {
        form.setData('delivery_days', [...form.data.delivery_days, '']);
    }

    function updateDeliveryDay(index: number, value: string) {
        const next = [...form.data.delivery_days];
        next[index] = value;
        form.setData('delivery_days', next);
    }

    function removeDeliveryDay(index: number) {
        form.setData(
            'delivery_days',
            form.data.delivery_days.filter((_, idx) => idx !== index),
        );
    }

    return (
        <AdminLayout
            title="New drop"
            actions={
                <Button variant="outline" asChild>
                    <Link href="/admin/drops">
                        <ArrowLeft className="size-4" />
                        Back to drops
                    </Link>
                </Button>
            }
        >
            <form onSubmit={submit} className="space-y-6">
                <Card>
                    <CardHeader>
                        <CardTitle>When and where</CardTitle>
                    </CardHeader>
                    <CardContent className="space-y-4">
                        <div className="space-y-1.5">
                            <Label htmlFor="name">Name</Label>
                            <Input
                                id="name"
                                placeholder="October drop"
                                value={form.data.name}
                                onChange={(e) => form.setData('name', e.target.value)}
                                required
                            />
                            {form.errors.name && <p className="text-xs text-destructive">{form.errors.name}</p>}
                        </div>

                        <div className="grid gap-4 sm:grid-cols-2">
                            <div className="space-y-1.5">
                                <Label htmlFor="opens_at">Orders open (Melbourne time)</Label>
                                <Input
                                    id="opens_at"
                                    type="datetime-local"
                                    value={form.data.opens_at}
                                    onChange={(e) => form.setData('opens_at', e.target.value)}
                                    required
                                />
                                {form.errors.opens_at && (
                                    <p className="text-xs text-destructive">{form.errors.opens_at}</p>
                                )}
                            </div>

                            <div className="space-y-1.5">
                                <Label htmlFor="closes_at">Orders close (optional)</Label>
                                <Input
                                    id="closes_at"
                                    type="datetime-local"
                                    value={form.data.closes_at}
                                    onChange={(e) => form.setData('closes_at', e.target.value)}
                                />
                                <p className="text-xs text-muted-foreground">
                                    Leave empty to stay open until it sells out, you close it, or the next drop opens.
                                </p>
                                {form.errors.closes_at && (
                                    <p className="text-xs text-destructive">{form.errors.closes_at}</p>
                                )}
                            </div>
                        </div>

                        <div className="flex items-start gap-3 rounded-lg border border-border p-3.5">
                            <Switch
                                id="published"
                                checked={form.data.published}
                                onCheckedChange={(checked) => form.setData('published', checked)}
                            />
                            <div className="space-y-0.5">
                                <Label htmlFor="published">Published</Label>
                                <p className="text-xs text-muted-foreground">
                                    Drafts are hidden from customers. A published drop goes live at its opening time,
                                    and closes the previous drop.
                                </p>
                            </div>
                        </div>

                        {!form.data.published && (
                            <div className="flex items-start gap-3 rounded-lg border border-border p-3.5">
                                <Switch
                                    id="announced"
                                    checked={form.data.announced}
                                    onCheckedChange={(checked) => form.setData('announced', checked)}
                                />
                                <div className="space-y-0.5">
                                    <Label htmlFor="announced">Announce the date on the website</Label>
                                    <p className="text-xs text-muted-foreground">
                                        Shows “Next drop: {'{date}'}” with a link to the wait list. The time, products
                                        and prices stay hidden until you publish.
                                    </p>
                                </div>
                            </div>
                        )}

                        <div className="space-y-2">
                            <div className="flex items-center justify-between">
                                <div>
                                    <Label>Delivery days</Label>
                                    <p className="text-xs text-muted-foreground">
                                        Customers choosing delivery pick one of these days.
                                    </p>
                                </div>
                                <Button type="button" variant="outline" size="sm" onClick={addDeliveryDay}>
                                    <Plus className="size-3.5" />
                                    Add a delivery day
                                </Button>
                            </div>
                            <div className="space-y-2">
                                {form.data.delivery_days.map((day, idx) => (
                                    <div key={idx} className="flex items-center gap-2">
                                        <Input
                                            type="date"
                                            value={day}
                                            onChange={(e) => updateDeliveryDay(idx, e.target.value)}
                                            className="max-w-xs"
                                            required
                                        />
                                        <Button
                                            type="button"
                                            variant="ghost"
                                            size="icon"
                                            onClick={() => removeDeliveryDay(idx)}
                                            aria-label="Remove delivery day"
                                        >
                                            <Trash2 className="size-4 text-destructive" />
                                        </Button>
                                    </div>
                                ))}
                            </div>
                        </div>
                    </CardContent>
                </Card>

                <div className="flex items-center gap-3">
                    <Button type="submit" disabled={form.processing}>
                        {form.processing ? 'Creating…' : 'Create drop'}
                    </Button>
                    <Button variant="outline" asChild>
                        <Link href="/admin/drops">Cancel</Link>
                    </Button>
                </div>
            </form>
        </AdminLayout>
    );
}
