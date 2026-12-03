import { Link } from '@inertiajs/react';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import { Button } from '@/components/ui/button';
import type { Paginator } from '@/types/admin';

interface PaginationProps<T> {
    paginator: Paginator<T>;
}

function decodeLabel(label: string): string {
    return label
        .replace(/&laquo;/g, '«')
        .replace(/&raquo;/g, '»')
        .replace(/&hellip;/g, '…')
        .trim();
}

export function Pagination<T>({ paginator }: PaginationProps<T>) {
    const currentPage = paginator.current_page ?? paginator.currentPage ?? 1;
    const lastPage = paginator.last_page ?? paginator.lastPage ?? 1;
    const prevUrl = paginator.prev_page_url ?? paginator.prevUrl ?? null;
    const nextUrl = paginator.next_page_url ?? paginator.nextUrl ?? null;
    const total = paginator.total ?? paginator.data.length;

    if (lastPage <= 1 && !prevUrl && !nextUrl) {
        return null;
    }

    return (
        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border px-4 py-3 text-sm text-muted-foreground">
            <span>
                Page {currentPage} of {lastPage} ({total} total)
            </span>

            {paginator.links && paginator.links.length > 0 ? (
                <div className="flex flex-wrap items-center gap-1">
                    {paginator.links.map((link, idx) => {
                        const label = decodeLabel(link.label);
                        if (!link.url) {
                            return (
                                <span
                                    key={`${idx}-${label}`}
                                    className="inline-flex h-8 min-w-8 items-center justify-center rounded-md px-2 text-xs text-muted-foreground/60"
                                >
                                    {label}
                                </span>
                            );
                        }
                        return (
                            <Button
                                key={`${idx}-${label}`}
                                variant={link.active ? 'default' : 'outline'}
                                size="sm"
                                className="h-8 min-w-8 px-2.5"
                                asChild
                            >
                                <Link href={link.url} preserveScroll>
                                    {label}
                                </Link>
                            </Button>
                        );
                    })}
                </div>
            ) : (
                <div className="flex items-center gap-2">
                    {prevUrl ? (
                        <Button variant="outline" size="sm" asChild>
                            <Link href={prevUrl} preserveScroll>
                                <ChevronLeft className="size-4" />
                                Previous
                            </Link>
                        </Button>
                    ) : (
                        <Button variant="outline" size="sm" disabled>
                            <ChevronLeft className="size-4" />
                            Previous
                        </Button>
                    )}
                    {nextUrl ? (
                        <Button variant="outline" size="sm" asChild>
                            <Link href={nextUrl} preserveScroll>
                                Next
                                <ChevronRight className="size-4" />
                            </Link>
                        </Button>
                    ) : (
                        <Button variant="outline" size="sm" disabled>
                            Next
                            <ChevronRight className="size-4" />
                        </Button>
                    )}
                </div>
            )}
        </div>
    );
}
