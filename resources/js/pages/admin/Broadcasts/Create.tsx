import { useEffect, useState, type FormEvent } from 'react';
import { Link, useForm, usePage } from '@inertiajs/react';
import { ArrowLeft } from 'lucide-react';
import { Alert } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';
import { Checkbox } from '@/components/ui/checkbox';
import { Input, Select, Textarea } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { AdminLayout } from '@/layouts/AdminLayout';
import type { SharedAdminProps } from '@/types/admin';

export interface BroadcastPreviewData {
    fullText: string;
    recipients: number;
    segments: number;
    characterCount: number;
    isGsm: boolean;
    estimatedCostCents: number;
    estimatedCostFormatted: string;
    lengthSummary: string;
    reachSummary: string;
    confirmationSummary: string;
    alphabetWarning: string | null;
    quietHoursWarning: string | null;
}

export interface BroadcastFormProps {
    postcodeOptions: { value: string; label: string }[];
    subscriberOptions: { id: number; label: string; subscribed: boolean }[];
    dropOptions: { id: number; name: string }[];
    initialPreview: BroadcastPreviewData;
}

export default function BroadcastsCreate({
    postcodeOptions,
    subscriberOptions,
    dropOptions,
    initialPreview,
}: BroadcastFormProps) {
    const { csrfToken } = usePage<SharedAdminProps>().props;
    const form = useForm({
        body: '',
        audience_scope: 'everyone',
        postcodes: [] as string[],
        subscriber_ids: [] as number[],
        drop_id: '',
    });

    const [preview, setPreview] = useState<BroadcastPreviewData>(initialPreview);
    const [subscriberSearch, setSubscriberSearch] = useState('');

    useEffect(() => {
        const timer = setTimeout(() => {
            fetch('/admin/sms-broadcasts/preview', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-CSRF-TOKEN': csrfToken,
                },
                body: JSON.stringify({
                    body: form.data.body,
                    audience_scope: form.data.audience_scope,
                    postcodes: form.data.postcodes,
                    subscriber_ids: form.data.subscriber_ids,
                }),
            })
                .then((res) => (res.ok ? res.json() : null))
                .then((data: BroadcastPreviewData | null) => {
                    if (data) setPreview(data);
                })
                .catch(() => {});
        }, 250);

        return () => clearTimeout(timer);
    }, [form.data.body, form.data.audience_scope, form.data.postcodes, form.data.subscriber_ids, csrfToken]);

    function submit(event: FormEvent) {
        event.preventDefault();
        form.transform((data) => ({
            ...data,
            drop_id: data.drop_id === '' ? null : Number.parseInt(data.drop_id, 10),
        }));
        form.post('/admin/sms-broadcasts');
    }

    const filteredSubscribers = subscriberOptions.filter((s) =>
        s.label.toLowerCase().includes(subscriberSearch.trim().toLowerCase()),
    );

    return (
        <AdminLayout
            title="New broadcast"
            actions={
                <Button variant="outline" asChild>
                    <Link href="/admin/sms-broadcasts">
                        <ArrowLeft className="size-4" />
                        Broadcasts
                    </Link>
                </Button>
            }
        >
            <form onSubmit={submit} className="space-y-6">
                <Card>
                    <CardHeader>
                        <CardTitle>Message</CardTitle>
                    </CardHeader>
                    <CardContent className="space-y-4">
                        <div className="space-y-1.5">
                            <Label htmlFor="body">Message</Label>
                            <Textarea
                                id="body"
                                rows={4}
                                maxLength={640}
                                value={form.data.body}
                                onChange={(e) => form.setData('body', e.target.value)}
                                required
                            />
                            <p className="text-xs text-muted-foreground">
                                “Ferguson Livestock:” is added at the start and “Reply STOP to opt out” at the end, as
                                the Spam Act requires. Curly quotes and dashes become plain ones, so they don’t halve
                                what each text holds.
                            </p>
                            {form.errors.body && <p className="text-xs text-destructive">{form.errors.body}</p>}
                        </div>

                        <div className="rounded-lg border border-border bg-muted/40 p-4 space-y-2">
                            <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                                What subscribers receive
                            </p>
                            <p className="whitespace-pre-wrap text-sm">{preview.fullText}</p>
                            <p className="text-xs text-muted-foreground">{preview.lengthSummary}</p>
                            {preview.alphabetWarning && (
                                <Alert variant="warning" className="mt-2 py-2 text-xs">
                                    {preview.alphabetWarning}
                                </Alert>
                            )}
                        </div>
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader>
                        <CardTitle>Who gets it</CardTitle>
                    </CardHeader>
                    <CardContent className="space-y-4">
                        <div className="space-y-2">
                            <Label>Send to</Label>
                            <div className="space-y-2">
                                {[
                                    { value: 'everyone', label: 'Everyone subscribed' },
                                    { value: 'postcodes', label: 'Only some postcodes' },
                                    { value: 'subscribers', label: 'Only chosen subscribers, such as testers' },
                                ].map((opt) => (
                                    <label key={opt.value} className="flex items-center gap-2.5 text-sm cursor-pointer">
                                        <input
                                            type="radio"
                                            name="audience_scope"
                                            value={opt.value}
                                            checked={form.data.audience_scope === opt.value}
                                            onChange={() => form.setData('audience_scope', opt.value)}
                                            className="accent-primary"
                                        />
                                        <span>{opt.label}</span>
                                    </label>
                                ))}
                            </div>
                        </div>

                        {form.data.audience_scope === 'postcodes' && (
                            <div className="space-y-2">
                                <Label>Postcodes</Label>
                                <div className="grid max-h-48 gap-2 overflow-y-auto rounded-lg border border-border p-3 sm:grid-cols-3">
                                    {postcodeOptions.map((pc) => (
                                        <label
                                            key={pc.value}
                                            className="flex items-center gap-2 text-sm cursor-pointer"
                                        >
                                            <Checkbox
                                                checked={form.data.postcodes.includes(pc.value)}
                                                onCheckedChange={(checked) =>
                                                    form.setData(
                                                        'postcodes',
                                                        checked === true
                                                            ? [...form.data.postcodes, pc.value]
                                                            : form.data.postcodes.filter((p) => p !== pc.value),
                                                    )
                                                }
                                            />
                                            <span>{pc.label}</span>
                                        </label>
                                    ))}
                                </div>
                            </div>
                        )}

                        {form.data.audience_scope === 'subscribers' && (
                            <div className="space-y-2">
                                <Label>Subscribers</Label>
                                <Input
                                    type="search"
                                    placeholder="Filter subscribers…"
                                    value={subscriberSearch}
                                    onChange={(e) => setSubscriberSearch(e.target.value)}
                                />
                                <div className="max-h-52 space-y-1.5 overflow-y-auto rounded-lg border border-border p-3">
                                    {filteredSubscribers.map((sub) => (
                                        <label
                                            key={sub.id}
                                            className="flex items-center gap-2.5 text-sm cursor-pointer"
                                        >
                                            <Checkbox
                                                checked={form.data.subscriber_ids.includes(sub.id)}
                                                onCheckedChange={(checked) =>
                                                    form.setData(
                                                        'subscriber_ids',
                                                        checked === true
                                                            ? [...form.data.subscriber_ids, sub.id]
                                                            : form.data.subscriber_ids.filter((id) => id !== sub.id),
                                                    )
                                                }
                                            />
                                            <span>{sub.label}</span>
                                        </label>
                                    ))}
                                </div>
                                <p className="text-xs text-muted-foreground">
                                    Only people who are still subscribed get the text.
                                </p>
                            </div>
                        )}

                        <div className="rounded-lg bg-muted/60 px-4 py-2.5 text-sm">
                            <span className="font-medium">Reaches:</span> {preview.reachSummary}
                        </div>

                        <div className="space-y-1.5">
                            <Label htmlFor="drop_id">About a drop (optional)</Label>
                            <Select
                                id="drop_id"
                                value={form.data.drop_id}
                                onChange={(e) => form.setData('drop_id', e.target.value)}
                            >
                                <option value="">None</option>
                                {dropOptions.map((d) => (
                                    <option key={d.id} value={d.id}>
                                        {d.name}
                                    </option>
                                ))}
                            </Select>
                            <p className="text-xs text-muted-foreground">
                                Scheduling then suggests the time the drop opens.
                            </p>
                        </div>
                    </CardContent>
                </Card>

                <div className="flex items-center gap-3">
                    <Button type="submit" disabled={form.processing}>
                        {form.processing ? 'Saving…' : 'Save draft'}
                    </Button>
                    <Button variant="outline" asChild>
                        <Link href="/admin/sms-broadcasts">Cancel</Link>
                    </Button>
                </div>
            </form>
        </AdminLayout>
    );
}
