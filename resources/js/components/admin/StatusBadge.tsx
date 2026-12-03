import { Badge } from '@/components/ui/badge';

interface StatusBadgeProps {
    color?: string;
    label: string;
    className?: string;
}

function mapVariant(color?: string): 'gray' | 'info' | 'warning' | 'success' | 'danger' {
    switch (color) {
        case 'info':
            return 'info';
        case 'warning':
            return 'warning';
        case 'success':
            return 'success';
        case 'danger':
            return 'danger';
        default:
            return 'gray';
    }
}

export function StatusBadge({ color, label, className }: StatusBadgeProps) {
    return (
        <Badge variant={mapVariant(color)} className={className}>
            {label}
        </Badge>
    );
}
