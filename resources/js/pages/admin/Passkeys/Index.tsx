import { useState, type FormEvent } from 'react';
import { router, usePage } from '@inertiajs/react';
import { KeyRound, Plus, RefreshCw, ShieldAlert, Trash2 } from 'lucide-react';
import { ConfirmDialog } from '@/components/admin/ConfirmDialog';
import { Alert } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { AdminLayout } from '@/layouts/AdminLayout';
import { decodeCreationOptions, encodeRegistrationCredential } from '@/lib/webauthn';
import type { SharedAdminProps } from '@/types/admin';

interface PasskeyRow {
    id: number;
    name: string;
    lastUsedAt: string | null;
    createdAt: string;
}

interface PasskeysIndexProps {
    passkeys: PasskeyRow[];
    recoveryCodesRemaining: number;
    canDeleteLastPasskey: boolean;
    newRecoveryCodes: string[] | null;
}

export default function PasskeysIndex({
    passkeys,
    recoveryCodesRemaining,
    canDeleteLastPasskey,
    newRecoveryCodes,
}: PasskeysIndexProps) {
    const { csrfToken } = usePage<SharedAdminProps>().props;
    const [passkeyName, setPasskeyName] = useState('');
    const [enrollBusy, setEnrollBusy] = useState(false);
    const [enrollError, setEnrollError] = useState<string | null>(null);
    const [deleteTarget, setDeleteTarget] = useState<PasskeyRow | null>(null);
    const [regenOpen, setRegenOpen] = useState(false);

    async function enrollPasskey(event: FormEvent) {
        event.preventDefault();
        setEnrollError(null);

        if (typeof window === 'undefined' || !window.PublicKeyCredential) {
            setEnrollError('This browser does not support passkeys.');
            return;
        }

        setEnrollBusy(true);
        try {
            const label = passkeyName.trim() || 'Passkey';
            const optionsResponse = await fetch('/admin/passkeys/register/options', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-CSRF-TOKEN': csrfToken,
                },
                body: JSON.stringify({ name: label }),
            });

            if (!optionsResponse.ok) {
                const payload = (await optionsResponse.json().catch(() => ({}))) as { message?: string };
                setEnrollError(payload.message ?? 'Could not start passkey enrollment.');
                return;
            }

            const rawOptions = (await optionsResponse.json()) as Parameters<typeof decodeCreationOptions>[0];
            const credential = await navigator.credentials.create(decodeCreationOptions(rawOptions));
            if (!(credential instanceof PublicKeyCredential)) {
                setEnrollError('Passkey creation was cancelled.');
                return;
            }

            const verifyResponse = await fetch('/admin/passkeys/register/verify', {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    Accept: 'application/json',
                    'X-CSRF-TOKEN': csrfToken,
                },
                body: JSON.stringify({
                    name: label,
                    credential: encodeRegistrationCredential(credential),
                }),
            });

            if (!verifyResponse.ok) {
                const payload = (await verifyResponse.json().catch(() => ({}))) as { message?: string };
                setEnrollError(payload.message ?? 'Could not save passkey.');
                return;
            }

            setPasskeyName('');
            router.reload();
        } catch (err) {
            setEnrollError(err instanceof Error ? err.message : 'Passkey enrollment was cancelled.');
        } finally {
            setEnrollBusy(false);
        }
    }

    return (
        <AdminLayout
            title="Passkeys & recovery codes"
            subtitle="Hardware keys, Face ID / Touch ID, and single-use backup codes."
        >
            <div className="space-y-6">
                {newRecoveryCodes && newRecoveryCodes.length > 0 && (
                    <Alert variant="warning" className="space-y-2">
                        <p className="font-semibold">
                            Save these single-use recovery codes somewhere safe (shown once):
                        </p>
                        <div className="grid grid-cols-2 gap-2 pt-1 font-mono text-sm sm:grid-cols-4">
                            {newRecoveryCodes.map((code) => (
                                <div key={code} className="rounded bg-background/80 px-2.5 py-1.5 text-center">
                                    {code}
                                </div>
                            ))}
                        </div>
                    </Alert>
                )}

                <Card>
                    <CardHeader>
                        <CardTitle>Enrolled passkeys</CardTitle>
                        <CardDescription>
                            Add a passkey on each device you sign in from so you don’t need a recovery code.
                        </CardDescription>
                    </CardHeader>
                    <CardContent className="space-y-4">
                        {enrollError && <Alert variant="destructive">{enrollError}</Alert>}

                        <form onSubmit={(e) => void enrollPasskey(e)} className="flex flex-wrap items-end gap-3">
                            <div className="min-w-60 flex-1 space-y-1.5 sm:max-w-xs">
                                <Label htmlFor="passkey_name">Passkey name</Label>
                                <Input
                                    id="passkey_name"
                                    placeholder="e.g. MacBook Pro or iPhone"
                                    value={passkeyName}
                                    onChange={(e) => setPasskeyName(e.target.value)}
                                />
                            </div>
                            <Button type="submit" disabled={enrollBusy}>
                                <Plus className="size-4" />
                                {enrollBusy ? 'Waiting for passkey…' : 'Add passkey'}
                            </Button>
                        </form>

                        {passkeys.length === 0 ? (
                            <p className="text-sm text-muted-foreground">No passkeys enrolled yet.</p>
                        ) : (
                            <Table>
                                <TableHeader>
                                    <TableRow>
                                        <TableHead>Name</TableHead>
                                        <TableHead>Added</TableHead>
                                        <TableHead>Last used</TableHead>
                                        <TableHead className="text-right">Actions</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {passkeys.map((pk) => {
                                        const deleteDisabled = !canDeleteLastPasskey && passkeys.length <= 1;
                                        return (
                                            <TableRow key={pk.id}>
                                                <TableCell className="font-medium">
                                                    <span className="inline-flex items-center gap-2">
                                                        <KeyRound className="size-4 text-muted-foreground" />
                                                        {pk.name}
                                                    </span>
                                                </TableCell>
                                                <TableCell className="text-xs text-muted-foreground">
                                                    {pk.createdAt}
                                                </TableCell>
                                                <TableCell className="text-xs text-muted-foreground">
                                                    {pk.lastUsedAt ?? 'Never'}
                                                </TableCell>
                                                <TableCell className="text-right">
                                                    <Button
                                                        variant="ghost"
                                                        size="sm"
                                                        disabled={deleteDisabled}
                                                        title={
                                                            deleteDisabled
                                                                ? 'Add another passkey before deleting the last one.'
                                                                : 'Remove passkey'
                                                        }
                                                        onClick={() => setDeleteTarget(pk)}
                                                    >
                                                        <Trash2 className="size-3.5 text-destructive" />
                                                    </Button>
                                                </TableCell>
                                            </TableRow>
                                        );
                                    })}
                                </TableBody>
                            </Table>
                        )}
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader>
                        <CardTitle>Recovery codes</CardTitle>
                        <CardDescription>
                            Single-use codes let you verify your login if you lose access to your passkeys.
                        </CardDescription>
                    </CardHeader>
                    <CardContent className="flex flex-wrap items-center justify-between gap-4">
                        <div className="flex items-center gap-2.5 text-sm">
                            <ShieldAlert className="size-4 text-muted-foreground" />
                            <span>
                                <strong>{recoveryCodesRemaining}</strong> recovery{' '}
                                {recoveryCodesRemaining === 1 ? 'code' : 'codes'} remaining
                            </span>
                        </div>
                        <Button variant="outline" onClick={() => setRegenOpen(true)}>
                            <RefreshCw className="size-4" />
                            Regenerate recovery codes
                        </Button>
                    </CardContent>
                </Card>
            </div>

            <ConfirmDialog
                open={deleteTarget !== null}
                onOpenChange={(open) => !open && setDeleteTarget(null)}
                title={`Remove passkey “${deleteTarget?.name ?? ''}”?`}
                description="This device will no longer be able to sign in with this passkey."
                confirmLabel="Remove"
                destructive
                onConfirm={() => {
                    if (deleteTarget) {
                        router.delete(`/admin/passkeys/${deleteTarget.id}`, {
                            onFinish: () => setDeleteTarget(null),
                        });
                    }
                }}
            />

            <ConfirmDialog
                open={regenOpen}
                onOpenChange={setRegenOpen}
                title="Generate new recovery codes?"
                description="Any existing unused recovery codes will stop working immediately."
                confirmLabel="Generate codes"
                onConfirm={() =>
                    router.post(
                        '/admin/passkeys/recovery-codes',
                        {},
                        {
                            onFinish: () => setRegenOpen(false),
                        },
                    )
                }
            />
        </AdminLayout>
    );
}
