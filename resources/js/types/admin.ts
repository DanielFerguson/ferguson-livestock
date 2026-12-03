export interface AdminUser {
    id: number;
    name: string;
    email: string;
}

export interface SharedAdminProps {
    auth: {
        user: AdminUser | null;
    };
    appName: string;
    appEnv: string;
    status: string | null;
    csrfToken: string;
    webPushPublicKey: string | null;
    pushIsSetUp: boolean;
    hasPushSubscription: boolean;
    adminAttentionCount?: number;
    notificationsCount?: number;
    [key: string]: unknown;
}

export interface AdminFlash {
    toast?: string;
    toast_error?: string;
    [key: string]: unknown;
}

export interface PaginationLink {
    url: string | null;
    label: string;
    active: boolean;
}

export interface Paginator<T> {
    data: T[];
    current_page?: number;
    last_page?: number;
    per_page?: number;
    total?: number;
    prev_page_url?: string | null;
    next_page_url?: string | null;
    links?: PaginationLink[];
    currentPage?: number;
    lastPage?: number;
    perPage?: number;
    prevUrl?: string | null;
    nextUrl?: string | null;
}

export interface NotificationActionItem {
    name: string;
    label: string;
    url: string;
}

export interface AdminNotification {
    id: string;
    title: string;
    body: string | null;
    status: string;
    readAt: string | null;
    createdAt: string;
    actions: NotificationActionItem[];
}

export type BadgeTone = 'gray' | 'info' | 'warning' | 'success' | 'danger';
