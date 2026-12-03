import * as React from 'react';
import { Switch as RadixSwitch } from 'radix-ui';
import { cn } from '@/lib/utils';

export const Switch = React.forwardRef<
    React.ComponentRef<typeof RadixSwitch.Root>,
    React.ComponentPropsWithoutRef<typeof RadixSwitch.Root>
>(({ className, ...props }, ref) => (
    <RadixSwitch.Root
        className={cn(
            'peer inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-full border-2 border-transparent bg-input shadow-2xs transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:bg-primary',
            className,
        )}
        {...props}
        ref={ref}
    >
        <RadixSwitch.Thumb
            className={cn(
                'pointer-events-none block size-4 rounded-full bg-background shadow-md ring-0 transition-transform data-[state=checked]:translate-x-4 data-[state=unchecked]:translate-x-0',
            )}
        />
    </RadixSwitch.Root>
));
Switch.displayName = 'Switch';
