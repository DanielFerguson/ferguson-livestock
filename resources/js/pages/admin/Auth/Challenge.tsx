import { useState, type FormEvent } from 'react';
import { Head, router, useForm, usePage } from '@inertiajs/react';
import { KeyRound, LogOut, ShieldCheck } from 'lucide-react';
import { BrandLogo } from '@/components/admin/BrandLogo';
import { Alert } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { decodeRequestOptions, encodeAssertionCredential } from '@/lib/webauthn';
import type { SharedAdminProps } from '@/types/admin';

interface ChallengeProps {
    hasPasskeys: boolean;
    hasRecoveryCodes: boolean;
}

export default function Challenge({ hasPasskeys, hasRecoveryCodes }: ChallengeProps) {
    const { appName, csrfToken } = usePage<SharedAdminProps>().props;
    const recoveryForm = useForm({ code: '' });
    const [showRecovery, setShowRecovery] = useState(!hasPasskeys);
    const [passkeyBusy, setPasskeyBusy] = useState(false);
    const [passkeyError, setPasskeyError] = useState<string | null>(null);

    async function verifyWithPasskey() {
        setPasskeyError(null);
        if (typeof window === 'undefined' || !window.PublicKeyCredential) {
            setPasskeyError('This browser does not support passkeys.');
            return;
        }

        setPasskeyBusy(true);
        try {
            const optionsResponse = await fetch('/admin/auth/challenge/passkey/options', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-CSRF-TOKEN': csrfToken,
                },
                body: JSON.stringify({}),
            });

            if (!optionsResponse.ok) {
                const payload = (await optionsResponse.json().catch(() => ({}))) as { message?: string };
                setPasskeyError(payload.message ?? 'Could not start passkey challenge.');
                return;
            }

            const rawOptions = (await optionsResponse.json()) as Parameters<typeof decodeRequestOptions>[0];
            const credential = await navigator.credentials.get(decodeRequestOptions(rawOptions));
            if (!(credential instanceof PublicKeyCredential)) {
                setPasskeyError('No passkey was selected.');
                return;
            }

            const verifyResponse = await fetch('/admin/auth/challenge/passkey/verify', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-CSRF-TOKEN': csrfToken,
                },
                body: JSON.stringify(encodeAssertionCredential(credential)),
            });

            const payload = (await verifyResponse.json().catch(() => ({}))) as {
                redirect?: string;
                message?: string;
            };

            if (!verifyResponse.ok) {
                setPasskeyError(payload.message ?? 'Passkey verification failed.');
                return;
            }

            window.location.href = payload.redirect ?? '/admin';
        } catch (err) {
            setPasskeyError(err instanceof Error ? err.message : 'Passkey verification was cancelled.');
        } finally {
            setPasskeyBusy(false);
        }
    }

    function submitRecoveryCode(event: FormEvent) {
        event.preventDefault();
        recoveryForm.post('/admin/auth/challenge/recovery');
    }

    return (
        <>
            <Head title={`Verify it’s you — ${appName}`} />
            <div className="flex min-h-screen flex-col items-center justify-center bg-background px-4 py-12">
                <BrandLogo name={appName} variant="auth" className="mb-8" />

                <Card className="w-full max-w-md">
                    <CardHeader className="text-center">
                        <CardTitle className="font-display text-2xl">Verify it’s you</CardTitle>
                        <CardDescription>
                            Confirm with a passkey or a single-use recovery code to open the admin.
                        </CardDescription>
                    </CardHeader>

                    <CardContent className="space-y-5">
                        {passkeyError && <Alert variant="destructive">{passkeyError}</Alert>}

                        {hasPasskeys && (
                            <Button
                                type="button"
                                className="w-full"
                                size="lg"
                                disabled={passkeyBusy}
                                onClick={() => void verifyWithPasskey()}
                            >
                                <KeyRound className="size-4" />
                                {passkeyBusy ? 'Waiting for passkey…' : 'Use a passkey'}
                            </Button>
                        )}

                        {hasRecoveryCodes && (
                            <div className="space-y-3">
                                {hasPasskeys && (
                                    <button
                                        type="button"
                                        onClick={() => setShowRecovery((v) => !v)}
                                        className="w-full text-center text-xs font-medium text-muted-foreground underline underline-offset-2 hover:text-foreground cursor-pointer"
                                    >
                                        {showRecovery ? 'Hide recovery code' : 'Use a recovery code instead'}
                                    </button>
                                )}

                                {showRecovery && (
                                    <form onSubmit={submitRecoveryCode} className="space-y-3">
                                        <div className="space-y-1.5">
                                            <Label htmlFor="code">Recovery code</Label>
                                            <Input
                                                id="code"
                                                name="code"
                                                placeholder="XXXX-XXXX"
                                                value={recoveryForm.data.code}
                                                onChange={(e) => recoveryForm.setData('code', e.target.value)}
                                                required
                                            />
                                            {recoveryForm.errors.code && (
                                                <p className="text-xs text-destructive">{recoveryForm.errors.code}</p>
                                            )}
                                        </div>
                                        <Button
                                            type="submit"
                                            variant={hasPasskeys ? 'outline' : 'default'}
                                            className="w-full"
                                            disabled={recoveryForm.processing}
                                        >
                                            <ShieldCheck className="size-4" />
                                            {recoveryForm.processing ? 'Checking…' : 'Verify recovery code'}
                                        </Button>
                                    </form>
                                )}
                            </div>
                        )}

                        {!hasPasskeys && !hasRecoveryCodes && (
                            <Alert variant="warning">
                                No passkeys or recovery codes are configured for this account. Run{' '}
                                <code className="font-mono text-xs">
                                    ferguson-livestock admin:enroll --recovery-codes
                                </code>{' '}
                                on the server.
                            </Alert>
                        )}

                        <div className="border-t border-border pt-3 text-center">
                            <Button
                                type="button"
                                variant="ghost"
                                size="sm"
                                onClick={() => router.post('/admin/logout')}
                            >
                                <LogOut className="size-4" />
                                Sign out
                            </Button>
                        </div>
                    </CardContent>
                </Card>
            </div>
        </>
    );
}
