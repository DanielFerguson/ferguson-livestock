import '../css/admin.css';
import { createInertiaApp, router } from '@inertiajs/react';
import { getServiceWorker } from './admin-push';

if (typeof document !== 'undefined') {
    const savedTheme = window.localStorage.getItem('fl-admin-theme');
    const prefersDark = window.matchMedia('(prefers-color-scheme: dark)').matches;
    if (savedTheme === 'dark' || (savedTheme === null && prefersDark)) {
        document.documentElement.classList.add('dark');
    } else {
        document.documentElement.classList.remove('dark');
    }

    getServiceWorker().catch(() => {});
}

void createInertiaApp({
    serverHead: true,
    progress: {
        color: '#4a6741',
    },
});

if (import.meta.env.DEV && typeof document !== 'undefined') {
    document.addEventListener('laravel:restarted', (event) => {
        event.preventDefault();
        router.reload();
    });
}
