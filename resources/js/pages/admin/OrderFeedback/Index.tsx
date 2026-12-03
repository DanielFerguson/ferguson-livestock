import { Link } from '@inertiajs/react';
import { Pagination } from '@/components/admin/Pagination';
import { Card, CardContent } from '@/components/ui/card';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { AdminLayout } from '@/layouts/AdminLayout';
import type { Paginator } from '@/types/admin';

interface OrderFeedbackRow {
    id: number;
    orderId: number;
    orderReference: string;
    customerName: string | null;
    rating: number;
    stars: string;
    comment: string | null;
    updatedAt: string;
}

interface OrderFeedbackIndexProps {
    feedback: Paginator<OrderFeedbackRow>;
}

export default function OrderFeedbackIndex({ feedback }: OrderFeedbackIndexProps) {
    return (
        <AdminLayout title="Order feedback" subtitle="Ratings and notes left by customers on their order page.">
            <Card>
                <CardContent className="p-0">
                    {feedback.data.length === 0 ? (
                        <p className="p-10 text-center text-sm text-muted-foreground">No feedback left yet.</p>
                    ) : (
                        <Table>
                            <TableHeader>
                                <TableRow>
                                    <TableHead>Order</TableHead>
                                    <TableHead>Customer</TableHead>
                                    <TableHead>Rating</TableHead>
                                    <TableHead>Comment</TableHead>
                                    <TableHead>Left</TableHead>
                                </TableRow>
                            </TableHeader>
                            <TableBody>
                                {feedback.data.map((row) => (
                                    <TableRow key={row.id}>
                                        <TableCell>
                                            <Link
                                                href={`/admin/orders/${row.orderId}`}
                                                className="font-mono font-medium hover:underline"
                                            >
                                                {row.orderReference}
                                            </Link>
                                        </TableCell>
                                        <TableCell>{row.customerName ?? '—'}</TableCell>
                                        <TableCell className="whitespace-nowrap font-medium">{row.stars}</TableCell>
                                        <TableCell className="max-w-md whitespace-pre-wrap text-sm">
                                            {row.comment ?? '—'}
                                        </TableCell>
                                        <TableCell className="whitespace-nowrap text-muted-foreground">
                                            {row.updatedAt}
                                        </TableCell>
                                    </TableRow>
                                ))}
                            </TableBody>
                        </Table>
                    )}
                    <Pagination paginator={feedback} />
                </CardContent>
            </Card>
        </AdminLayout>
    );
}
