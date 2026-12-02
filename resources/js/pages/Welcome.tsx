interface Props {
    laravelVersion: string;
}

export default function Welcome({ laravelVersion }: Props) {
    return (
        <main className="flex min-h-screen items-center justify-center bg-cream text-forest">
            <p className="font-display text-2xl">Ferguson Livestock · Laravel Rust v{laravelVersion}</p>
        </main>
    );
}
