import { useState, type FormEvent } from 'react';
import { Head, useForm, usePage } from '@inertiajs/react';
import { KeyRound, Lock } from 'lucide-react';
import { BrandLogo } from '@/components/admin/BrandLogo';
import { Alert } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { decodeRequestOptions, encodeAssertionCredential } from '@/lib/webauthn';
import type { SharedAdminProps } from '@/types/admin';

interface LoginProps {
    hasPasskeys: boolean;
    defaultEmail: string;
    status: string | null;
}

export default function Login({ hasPasskeys, defaultEmail, status }: LoginProps) {
    const { appName, csrfToken } = usePage<SharedAdminProps>().props;
    const form = useForm({
        email: defaultEmail ?? '',
        password: '',
    });

    const [passkeyBusy, setPasskeyBusy] = useState(false);
    const [passkeyError, setPasskeyError] = useState<string | null>(null);

    function submitPassword(event: FormEvent) {
        event.preventDefault();
        form.post('/admin/login');
    }

    async function signInWithPasskey() {
        setPasskeyError(null);

        if (typeof window === 'undefined' || !window.PublicKeyCredential) {
            setPasskeyError('This browser does not support passkeys.');
            return;
        }

        setPasskeyBusy(true);
        try {
            const optionsResponse = await fetch('/admin/login/passkey/options', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-CSRF-TOKEN': csrfToken,
                },
                body: JSON.stringify({ email: form.data.email || null }),
            });

            if (!optionsResponse.ok) {
                const payload = (await optionsResponse.json().catch(() => ({}))) as { message?: string };
                setPasskeyError(payload.message ?? 'Could not start passkey sign-in.');
                return;
            }

            const rawOptions = (await optionsResponse.json()) as Parameters<typeof decodeRequestOptions>[0];
            const credential = await navigator.credentials.get(decodeRequestOptions(rawOptions));
            if (!(credential instanceof PublicKeyCredential)) {
                setPasskeyError('No passkey was selected.');
                return;
            }

            const verifyResponse = await fetch('/admin/login/passkey/verify', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-CSRF-TOKEN': csrfToken,
                },
                body: JSON.stringify(encodeAssertionCredential(credential)),
            });

            const verifyPayload = (await verifyResponse.json().catch(() => ({}))) as {
                redirect?: string;
                message?: string;
            };

            if (!verifyResponse.ok) {
                setPasskeyError(verifyPayload.message ?? 'Passkey verification failed.');
                return;
            }

            window.location.href = verifyPayload.redirect ?? '/admin';
        } catch (err) {
            setPasskeyError(err instanceof Error ? err.message : 'Passkey sign-in was cancelled.');
        } finally {
            setPasskeyBusy(false);
        }
    }

    return (
        <>
            <Head title={`Sign in — ${appName}`} />
            <div className="flex min-h-screen flex-col items-center justify-center bg-background px-4 py-12">
                <BrandLogo name={appName} variant="auth" className="mb-8" />

                <Card className="w-full max-w-md">
                    <CardHeader className="text-center">
                        <CardTitle className="font-display text-2xl">Sign in</CardTitle>
                        <CardDescription>Shop administration for drops, orders, and texts.</CardDescription>
                    </CardHeader>

                    <CardContent className="space-y-5">
                        {status && <Alert variant="success">{status}</Alert>}
                        {passkeyError && <Alert variant="destructive">{passkeyError}</Alert>}

                        {hasPasskeys && (
                            <div className="space-y-3">
                                <Button
                                    type="button"
                                    className="w-full"
                                    size="lg"
                                    disabled={passkeyBusy}
                                    onClick={() => void signInWithPasskey()}
                                >
                                    <KeyRound className="size-4" />
                                    {passkeyBusy ? 'Waiting for passkey…' : 'Sign in with a passkey'}
                                </Button>
                                <div className="relative flex items-center py-1">
                                    <span className="w-full border-t border-border" />
                                    <span className="shrink-0 bg-card px-2 text-xs uppercase tracking-wide text-muted-foreground">
                                        or password
                                    </span>
                                    <span className="w-full border-t border-border" />
                                </div>
                            </div>
                        )}

                        <form onSubmit={submitPassword} className="space-y-4">
                            <div className="space-y-1.5">
                                <Label htmlFor="email">Email</Label>
                                <Input
                                    id="email"
                                    name="email"
                                    type="email"
                                    autoComplete="username webauthn"
                                    value={form.data.email}
                                    onChange={(e) => form.setData('email', e.target.value)}
                                    required
                                />
                                {form.errors.email && <p className="text-xs text-destructive">{form.errors.email}</p>}
                            </div>

                            <div className="space-y-1.5">
                                <Label htmlFor="password">Password</Label>
                                <Input
                                    id="password"
                                    name="password"
                                    type="password"
                                    autoComplete="current-password"
                                    value={form.data.password}
                                    onChange={(e) => form.setData('password', e.target.value)}
                                    required
                                />
                                {form.errors.password && (
                                    <p className="text-xs text-destructive">{form.errors.password}</p>
                                )}
                            </div>

                            <Button
                                type="submit"
                                variant={hasPasskeys ? 'outline' : 'default'}
                                className="w-full"
                                disabled={form.processing}
                            >
                                <Lock className="size-4" />
                                {form.processing ? 'Signing in…' : 'Sign in with password'}
                            </Button>
                        </form>
                    </CardContent>
                </Card>
            </div>
        </>
    );
}
