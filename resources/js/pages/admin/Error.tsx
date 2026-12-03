import { Head, Link } from '@inertiajs/react';
import { BrandLogo } from '@/components/admin/BrandLogo';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';

interface ErrorProps {
    error: {
        status: number;
        message: string;
    };
}

export default function AdminError({ error }: ErrorProps) {
    return (
        <>
            <Head title={`${error.status} — Ferguson Livestock Admin`} />
            <div className="flex min-h-screen flex-col items-center justify-center bg-background px-4 py-12">
                <BrandLogo variant="auth" className="mb-8" />
                <Card className="w-full max-w-md text-center">
                    <CardHeader>
                        <CardTitle className="font-display text-4xl">{error.status}</CardTitle>
                    </CardHeader>
                    <CardContent className="space-y-5">
                        <p className="text-sm text-muted-foreground">{error.message}</p>
                        <Button asChild>
                            <Link href="/admin">Back to dashboard</Link>
                        </Button>
                    </CardContent>
                </Card>
            </div>
        </>
    );
}
