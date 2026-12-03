import * as React from 'react';
import { Check } from 'lucide-react';
import { Checkbox as RadixCheckbox } from 'radix-ui';
import { cn } from '@/lib/utils';

export const Checkbox = React.forwardRef<
    React.ComponentRef<typeof RadixCheckbox.Root>,
    React.ComponentPropsWithoutRef<typeof RadixCheckbox.Root>
>(({ className, ...props }, ref) => (
    <RadixCheckbox.Root
        ref={ref}
        className={cn(
            'peer size-4 shrink-0 rounded-sm border border-input bg-card shadow-2xs focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:border-primary data-[state=checked]:bg-primary data-[state=checked]:text-primary-foreground dark:bg-background/70 cursor-pointer',
            className,
        )}
        {...props}
    >
        <RadixCheckbox.Indicator className="flex items-center justify-center text-current">
            <Check className="size-3.5" />
        </RadixCheckbox.Indicator>
    </RadixCheckbox.Root>
));
Checkbox.displayName = 'Checkbox';
