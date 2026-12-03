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
                isAuth ? 'flex-col gap-3 text-center' : 'min-w-0 gap-2',
                className,
            )}
        >
            <img
                src="/android-chrome-192x192.png"
                width={isAuth ? 88 : 32}
                height={isAuth ? 88 : 32}
                alt=""
                className={cn('shrink-0 rounded-full object-cover ring-1 ring-border', isAuth ? 'size-22' : 'size-8')}
            />
            <span
                className={cn(
                    'font-display font-semibold tracking-tight',
                    isAuth ? 'text-3xl leading-none sm:text-4xl' : 'whitespace-nowrap text-[1.125rem] leading-none',
                )}
            >
                {name}
            </span>
        </span>
    );
}
