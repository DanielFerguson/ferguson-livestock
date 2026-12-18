import { useEffect, useState, type ReactNode } from 'react';
import { Head, Link, router, usePage } from '@inertiajs/react';
import {
    AlertTriangle,
    Beef,
    CalendarDays,
    CheckCircle2,
    KeyRound,
    LayoutDashboard,
    LogOut,
    Megaphone,
    Menu,
    MessageSquareText,
    Moon,
    Package,
    PanelLeftClose,
    PanelLeftOpen,
    Send,
    ShoppingBag,
    Star,
    Sun,
    Trophy,
    Users,
    Webhook,
    X,
} from 'lucide-react';
import { setAppBadge } from '@/admin-push';
import { BrandLogo } from '@/components/admin/BrandLogo';
import { NotificationsDrawer } from '@/components/admin/NotificationsDrawer';
import { PushWarningBanner } from '@/components/admin/PushWarningBanner';
import { Alert } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { cn } from '@/lib/utils';
import type { AdminFlash, SharedAdminProps } from '@/types/admin';

interface AdminLayoutProps {
    title: string;
    subtitle?: string;
    actions?: ReactNode;
    children: ReactNode;
    fullWidth?: boolean;
}

interface NavItem {
    label: string;
    href: string;
    icon: React.ComponentType<{ className?: string }>;
    badge?: number;
}

interface NavGroup {
    label?: string;
    items: NavItem[];
}

export function AdminLayout({ title, subtitle, actions, children, fullWidth = false }: AdminLayoutProps) {
    const page = usePage<SharedAdminProps>();
    const { auth, appName, adminAttentionCount, status } = page.props;
    const flash = page.flash as AdminFlash;
    const currentUrl = page.url;

    const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
    const [mobileOpen, setMobileOpen] = useState(false);
    const [dismissedFlash, setDismissedFlash] = useState<string | null>(null);
    const [isDark, setIsDark] = useState<boolean>(() => {
        if (typeof document === 'undefined') {
            return false;
        }
        return document.documentElement.classList.contains('dark');
    });

    useEffect(() => {
        if (typeof adminAttentionCount === 'number') {
            setAppBadge(adminAttentionCount);
        }
    }, [adminAttentionCount]);

    const flashKey = `${flash.toast ?? ''}|${flash.toast_error ?? ''}|${status ?? ''}`;
    useEffect(() => {
        setDismissedFlash(null);
    }, [flashKey]);

    function toggleTheme() {
        const next = !isDark;
        setIsDark(next);
        if (next) {
            document.documentElement.classList.add('dark');
            window.localStorage.setItem('fl-admin-theme', 'dark');
        } else {
            document.documentElement.classList.remove('dark');
            window.localStorage.setItem('fl-admin-theme', 'light');
        }
    }

    function isActive(href: string): boolean {
        const path = currentUrl.split('?')[0];
        if (href === '/admin') {
            return path === '/admin' || path === '/admin/';
        }
        return path === href || path.startsWith(`${href}/`);
    }

    const navGroups: NavGroup[] = [
        {
            items: [{ label: 'Dashboard', href: '/admin', icon: LayoutDashboard }],
        },
        {
            label: 'Shop',
            items: [
                { label: 'Drops', href: '/admin/drops', icon: CalendarDays },
                { label: 'Products', href: '/admin/products', icon: Package },
                { label: 'Awards', href: '/admin/awards', icon: Trophy },
                { label: 'Orders', href: '/admin/orders', icon: ShoppingBag },
                { label: 'Order feedback', href: '/admin/order-feedback', icon: Star },
            ],
        },
        {
            label: 'Texts',
            items: [
                { label: 'Order texts', href: '/admin/order-texts', icon: Send },
                { label: 'Broadcasts', href: '/admin/sms-broadcasts', icon: Megaphone },
                {
                    label: 'Conversations',
                    href: '/admin/conversations',
                    icon: MessageSquareText,
                    badge: adminAttentionCount && adminAttentionCount > 0 ? adminAttentionCount : undefined,
                },
                { label: 'Subscribers', href: '/admin/subscribers', icon: Users },
            ],
        },
        {
            label: 'System',
            items: [
                { label: 'Stripe events', href: '/admin/stripe-events', icon: Webhook },
                { label: 'Passkeys', href: '/admin/passkeys', icon: KeyRound },
            ],
        },
    ];

    const toastMessage = typeof flash.toast === 'string' ? flash.toast : typeof status === 'string' ? status : null;
    const errorToast = typeof flash.toast_error === 'string' ? flash.toast_error : null;

    const sidebarNav = (collapsed: boolean) => (
        <nav className="flex-1 space-y-5 overflow-y-auto px-3 py-4">
            {navGroups.map((group, groupIdx) => (
                <div key={group.label ?? `group-${groupIdx}`} className="space-y-1">
                    {group.label && !collapsed && (
                        <p className="px-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
                            {group.label}
                        </p>
                    )}
                    {group.items.map((item) => {
                        const Icon = item.icon;
                        const active = isActive(item.href);
                        return (
                            <Link
                                key={item.href}
                                href={item.href}
                                onClick={() => setMobileOpen(false)}
                                title={collapsed ? item.label : undefined}
                                className={cn(
                                    'flex items-center justify-between gap-2.5 rounded-lg px-3 py-2 text-sm font-medium transition-colors',
                                    active
                                        ? 'bg-sidebar-accent text-sidebar-accent-foreground'
                                        : 'text-sidebar-foreground/80 hover:bg-sidebar-accent/60 hover:text-sidebar-foreground',
                                    collapsed && 'justify-center px-2',
                                )}
                            >
                                <span className="flex items-center gap-2.5">
                                    <Icon className={cn('size-4 shrink-0', active && 'text-primary')} />
                                    {!collapsed && <span>{item.label}</span>}
                                </span>
                                {!collapsed && item.badge !== undefined && (
                                    <span className="inline-flex min-w-5 items-center justify-center rounded-full bg-amber-600 px-1.5 text-xs font-semibold leading-5 text-white">
                                        {item.badge}
                                    </span>
                                )}
                            </Link>
                        );
                    })}
                </div>
            ))}
        </nav>
    );

    return (
        <>
            <Head title={`${title} — ${appName}`} />

            <div className="flex min-h-screen bg-background text-foreground">
                {/* Desktop sidebar */}
                <aside
                    className={cn(
                        'no-print hidden shrink-0 flex-col border-r border-sidebar-border bg-sidebar transition-all lg:sticky lg:top-0 lg:flex lg:h-screen',
                        sidebarCollapsed ? 'w-16' : 'w-64',
                    )}
                >
                    <div
                        className={cn(
                            'flex h-16 shrink-0 items-center border-b border-sidebar-border px-3.5',
                            sidebarCollapsed ? 'justify-center px-2' : 'justify-between gap-2',
                        )}
                    >
                        {!sidebarCollapsed && (
                            <Link href="/admin" className="min-w-0 focus:outline-none">
                                <BrandLogo name={appName} />
                            </Link>
                        )}
                        <Button
                            variant="ghost"
                            size="icon"
                            className="shrink-0"
                            onClick={() => setSidebarCollapsed((c) => !c)}
                            aria-label={sidebarCollapsed ? 'Expand sidebar' : 'Collapse sidebar'}
                        >
                            {sidebarCollapsed ? (
                                <PanelLeftOpen className="size-4" />
                            ) : (
                                <PanelLeftClose className="size-4" />
                            )}
                        </Button>
                    </div>

                    {sidebarNav(sidebarCollapsed)}

                    {!sidebarCollapsed && (
                        <div className="border-t border-sidebar-border p-3">
                            <a
                                href="/"
                                target="_blank"
                                rel="noreferrer"
                                className="flex items-center gap-2 rounded-lg px-3 py-2 text-xs font-medium text-muted-foreground transition-colors hover:bg-sidebar-accent/60 hover:text-foreground"
                            >
                                <Beef className="size-3.5" />
                                View storefront
                            </a>
                        </div>
                    )}
                </aside>

                {/* Mobile sidebar drawer */}
                {mobileOpen && (
                    <div className="no-print fixed inset-0 z-50 flex lg:hidden">
                        <div className="fixed inset-0 bg-black/50" onClick={() => setMobileOpen(false)} />
                        <aside className="relative z-10 flex w-72 max-w-[85vw] flex-col border-r border-sidebar-border bg-sidebar">
                            <div className="flex h-16 items-center justify-between border-b border-sidebar-border px-4">
                                <Link href="/admin" onClick={() => setMobileOpen(false)}>
                                    <BrandLogo name={appName} />
                                </Link>
                                <Button
                                    variant="ghost"
                                    size="icon"
                                    onClick={() => setMobileOpen(false)}
                                    aria-label="Close navigation"
                                >
                                    <X className="size-4" />
                                </Button>
                            </div>
                            {sidebarNav(false)}
                        </aside>
                    </div>
                )}

                <div className="flex min-w-0 flex-1 flex-col">
                    {/* Top bar */}
                    <header className="no-print sticky top-0 z-30 flex h-16 shrink-0 items-center justify-between gap-3 border-b border-border bg-card/95 px-4 backdrop-blur-sm sm:px-6">
                        <div className="flex items-center gap-3">
                            <Button
                                variant="ghost"
                                size="icon"
                                className="lg:hidden"
                                onClick={() => setMobileOpen(true)}
                                aria-label="Open navigation"
                            >
                                <Menu className="size-5" />
                            </Button>
                            <Link href="/admin" className="lg:hidden">
                                <BrandLogo name={appName} />
                            </Link>
                        </div>

                        <div className="flex items-center gap-1.5 sm:gap-2">
                            <NotificationsDrawer />
                            <Button
                                variant="ghost"
                                size="icon"
                                onClick={toggleTheme}
                                aria-label={isDark ? 'Switch to light mode' : 'Switch to dark mode'}
                                title={isDark ? 'Light mode' : 'Dark mode'}
                            >
                                {isDark ? <Sun className="size-4" /> : <Moon className="size-4" />}
                            </Button>
                            {auth.user && (
                                <span className="hidden px-2 text-xs text-muted-foreground sm:inline">
                                    {auth.user.name}
                                </span>
                            )}
                            <Button
                                variant="ghost"
                                size="sm"
                                onClick={() => router.post('/admin/logout')}
                                title="Log out"
                            >
                                <LogOut className="size-4" />
                                <span className="hidden sm:inline">Log out</span>
                            </Button>
                        </div>
                    </header>

                    <main className={cn('mx-auto w-full flex-1 px-4 py-6 sm:px-6 lg:px-8', !fullWidth && 'max-w-7xl')}>
                        <PushWarningBanner />

                        {errorToast && dismissedFlash !== flashKey && (
                            <Alert variant="destructive" className="mb-5 flex items-start justify-between gap-3">
                                <div className="flex items-start gap-2.5">
                                    <AlertTriangle className="mt-0.5 size-4 shrink-0" />
                                    <p className="whitespace-pre-wrap">{errorToast}</p>
                                </div>
                                <button
                                    type="button"
                                    onClick={() => setDismissedFlash(flashKey)}
                                    className="opacity-70 hover:opacity-100 cursor-pointer"
                                    aria-label="Dismiss"
                                >
                                    <X className="size-4" />
                                </button>
                            </Alert>
                        )}

                        {toastMessage && dismissedFlash !== flashKey && (
                            <Alert variant="success" className="mb-5 flex items-start justify-between gap-3">
                                <div className="flex items-start gap-2.5">
                                    <CheckCircle2 className="mt-0.5 size-4 shrink-0" />
                                    <p>{toastMessage}</p>
                                </div>
                                <button
                                    type="button"
                                    onClick={() => setDismissedFlash(flashKey)}
                                    className="opacity-70 hover:opacity-100 cursor-pointer"
                                    aria-label="Dismiss"
                                >
                                    <X className="size-4" />
                                </button>
                            </Alert>
                        )}

                        <div className="mb-6 flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between">
                            <div className="min-w-0">
                                <h1 className="font-display text-3xl tracking-tight text-foreground sm:text-4xl">
                                    {title}
                                </h1>
                                {subtitle && <p className="mt-1 text-sm text-muted-foreground">{subtitle}</p>}
                            </div>
                            {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
                        </div>

                        {children}
                    </main>
                </div>
            </div>
        </>
    );
}
