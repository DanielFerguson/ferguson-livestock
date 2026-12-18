import { useRef, useState, type FormEvent } from 'react';
import { useForm } from '@inertiajs/react';
import { ExternalLink, Pencil, Star } from 'lucide-react';
import { ConfirmDialog } from '@/components/admin/ConfirmDialog';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';
import { Input, Select } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { AdminLayout } from '@/layouts/AdminLayout';

const categories = { animal: 'Individual animal', group: 'Group', handler: 'Handler' };

interface Award {
    id: number;
    category: keyof typeof categories;
    animal: string | null;
    event: string;
    year: number;
    title: string;
    featured: boolean;
}

interface AwardsProps {
    awards: Award[];
    currentYear: number;
}

function suggestions(values: string[]) {
    return [...new Set(values)].sort().map((value) => <option key={value} value={value} />);
}

export default function AwardsIndex({ awards, currentYear }: AwardsProps) {
    const [editing, setEditing] = useState<Award | null>(null);
    const [confirming, setConfirming] = useState(false);
    const [search, setSearch] = useState('');
    const editor = useRef<HTMLFormElement>(null);
    const form = useForm({
        category: 'animal' as Award['category'],
        animal: '',
        year: String(currentYear),
        event: '',
        title: '',
        featured: false,
    });
    const filtered = awards.filter((award) =>
        [award.animal ?? categories[award.category], award.event, award.title, award.year]
            .join(' ')
            .toLowerCase()
            .includes(search.trim().toLowerCase()),
    );

    function reset() {
        setEditing(null);
        setConfirming(false);
        form.reset();
        form.clearErrors();
    }

    function edit(award: Award) {
        setEditing(award);
        form.clearErrors();
        form.setData({
            category: award.category,
            animal: award.animal ?? '',
            year: String(award.year),
            event: award.event,
            title: award.title,
            featured: award.featured,
        });
        editor.current?.scrollIntoView({ block: 'start' });
        editor.current?.querySelector('select')?.focus({ preventScroll: true });
    }

    function submit(event: FormEvent) {
        event.preventDefault();
        if (editing) {
            form.patch(`/admin/awards/${editing.id}`, { onSuccess: reset });
            return;
        }
        form.post('/admin/awards', {
            preserveScroll: true,
            onSuccess: () => {
                form.reset('title', 'featured');
                setSearch('');
                editor.current?.querySelector<HTMLInputElement>('#award-title')?.focus();
            },
        });
    }

    return (
        <AdminLayout
            title="Awards"
            subtitle="Saved results appear on the website immediately."
            actions={
                <Button asChild variant="outline">
                    <a href="/show-results" target="_blank" rel="noreferrer">
                        View show results <ExternalLink className="size-4" />
                    </a>
                </Button>
            }
        >
            <div className="grid items-start gap-6 xl:grid-cols-[23rem_minmax(0,1fr)]">
                <form ref={editor} onSubmit={submit} className="scroll-mt-24">
                    <Card>
                        <CardHeader>
                            <CardTitle>{editing ? 'Edit award' : 'Add an award'}</CardTitle>
                        </CardHeader>
                        <CardContent>
                            <fieldset disabled={form.processing} className="space-y-4">
                                <div className="grid grid-cols-[1fr_6rem] gap-3">
                                    <div className="space-y-2">
                                        <Label htmlFor="category">Category</Label>
                                        <Select
                                            id="category"
                                            value={form.data.category}
                                            onChange={(e) =>
                                                form.setData('category', e.target.value as Award['category'])
                                            }
                                        >
                                            {Object.entries(categories).map(([value, label]) => (
                                                <option key={value} value={value}>
                                                    {label}
                                                </option>
                                            ))}
                                        </Select>
                                    </div>
                                    <div className="space-y-2">
                                        <Label htmlFor="year">Year</Label>
                                        <Input
                                            id="year"
                                            type="number"
                                            required
                                            min={1900}
                                            max={currentYear}
                                            value={form.data.year}
                                            onChange={(e) => form.setData('year', e.target.value)}
                                        />
                                    </div>
                                </div>
                                {form.data.category === 'animal' && (
                                    <div className="space-y-2">
                                        <Label htmlFor="animal">Animal name</Label>
                                        <Input
                                            id="animal"
                                            required
                                            maxLength={100}
                                            list="animals"
                                            placeholder="Choose or type a registered name"
                                            value={form.data.animal}
                                            onChange={(e) => form.setData('animal', e.target.value)}
                                        />
                                        <datalist id="animals">
                                            {suggestions(
                                                awards.flatMap((award) => (award.animal ? [award.animal] : [])),
                                            )}
                                        </datalist>
                                    </div>
                                )}
                                <div className="space-y-2">
                                    <Label htmlFor="event">Show or event</Label>
                                    <Input
                                        id="event"
                                        required
                                        maxLength={120}
                                        list="events"
                                        placeholder="e.g. Clunes Show"
                                        value={form.data.event}
                                        onChange={(e) => form.setData('event', e.target.value)}
                                    />
                                    <datalist id="events">{suggestions(awards.map((award) => award.event))}</datalist>
                                </div>
                                <div className="space-y-2">
                                    <Label htmlFor="award-title">Award title</Label>
                                    <Input
                                        id="award-title"
                                        required
                                        maxLength={160}
                                        list="titles"
                                        placeholder="e.g. Champion Murray Grey Bull"
                                        value={form.data.title}
                                        onChange={(e) => form.setData('title', e.target.value)}
                                    />
                                    <datalist id="titles">
                                        {suggestions(
                                            awards
                                                .filter((award) => award.category === form.data.category)
                                                .map((award) => award.title),
                                        )}
                                    </datalist>
                                </div>
                                {form.data.category === 'animal' && (
                                    <div className="space-y-2">
                                        <Label className="flex items-center gap-2">
                                            <input
                                                type="checkbox"
                                                checked={form.data.featured}
                                                onChange={(e) => form.setData('featured', e.target.checked)}
                                            />
                                            Feature on the show results page
                                        </Label>
                                        <p className="text-sm text-muted-foreground">
                                            The two newest selected titles appear at the top. Repeat wins at the same
                                            show share a highlight.
                                        </p>
                                    </div>
                                )}
                                {Object.entries(form.errors).map(([key, error]) => (
                                    <p key={key} role="alert" className="text-sm text-destructive">
                                        {error}
                                    </p>
                                ))}
                                <div className="flex flex-wrap gap-2">
                                    <Button type="submit">{editing ? 'Save changes' : 'Publish award'}</Button>
                                    {editing && (
                                        <>
                                            <Button type="button" variant="outline" onClick={reset}>
                                                Cancel
                                            </Button>
                                            <Button
                                                type="button"
                                                variant="destructive"
                                                onClick={() => setConfirming(true)}
                                            >
                                                Delete
                                            </Button>
                                        </>
                                    )}
                                </div>
                            </fieldset>
                        </CardContent>
                    </Card>
                </form>
                <Card>
                    <CardHeader>
                        <CardTitle>Published awards ({awards.length})</CardTitle>
                        <Input
                            type="search"
                            aria-label="Search awards"
                            placeholder="Search by name, show, year or title"
                            value={search}
                            onChange={(e) => setSearch(e.target.value)}
                        />
                    </CardHeader>
                    <CardContent>
                        {!filtered.length && <p className="text-sm text-muted-foreground">No awards found.</p>}
                        <ul className="divide-y">
                            {filtered.map((award) => (
                                <li key={award.id} className="flex items-center justify-between gap-3 py-3 text-sm">
                                    <div className="min-w-0 wrap-anywhere">
                                        <p className="font-semibold">
                                            {award.animal ?? categories[award.category]}{' '}
                                            {award.featured && (
                                                <Star aria-label="Featured" className="inline size-4 text-amber-600" />
                                            )}
                                        </p>
                                        <p>{award.title}</p>
                                        <p className="text-muted-foreground">
                                            {award.event} {award.year}
                                        </p>
                                    </div>
                                    <Button
                                        type="button"
                                        size="sm"
                                        variant="outline"
                                        disabled={form.processing}
                                        onClick={() => edit(award)}
                                    >
                                        <Pencil className="size-4" /> Edit
                                    </Button>
                                </li>
                            ))}
                        </ul>
                    </CardContent>
                </Card>
            </div>
            {editing && (
                <ConfirmDialog
                    open={confirming}
                    onOpenChange={setConfirming}
                    title="Remove this award?"
                    description={`${editing.title} at ${editing.event} ${editing.year} will be removed from the website.`}
                    confirmLabel="Delete award"
                    destructive
                    busy={form.processing}
                    onConfirm={() => form.delete(`/admin/awards/${editing.id}`, { onSuccess: reset })}
                />
            )}
        </AdminLayout>
    );
}
