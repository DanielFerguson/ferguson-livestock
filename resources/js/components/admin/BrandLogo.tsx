import { cn } from '@/lib/utils';

interface BrandLogoProps {
    name?: string;
    variant?: 'bar' | 'auth';
    className?: string;
}

export function BrandLogo({ name = 'Ferguson Livestock', variant = 'bar', className }: BrandLogoProps) {
    const isAuth = variant === 'auth';

    return (
        <span
            className={cn(
                'inline-flex items-center text-foreground',
                isAuth ? 'flex-col gap-3 text-center' : 'gap-2.5',
                className,
            )}
        >
            <img
                src="/android-chrome-192x192.png"
                width={isAuth ? 88 : 38}
                height={isAuth ? 88 : 38}
                alt=""
                className={cn('shrink-0 rounded-full object-cover ring-1 ring-border', isAuth ? 'size-22' : 'size-9')}
            />
            <span
                className={cn(
                    'font-display font-semibold leading-none tracking-tight',
                    isAuth ? 'text-3xl sm:text-4xl' : 'text-xl',
                )}
            >
                {name}
            </span>
        </span>
    );
}
