import * as React from "react";
import { Slot } from "@radix-ui/react-slot";
import { cva, type VariantProps } from "class-variance-authority";
import { Loader2 } from "lucide-react";
import { cn } from "@/lib/utils";

const buttonVariants = cva(
  "inline-flex items-center justify-center whitespace-nowrap font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/60 focus-visible:ring-offset-1 focus-visible:ring-offset-canvas disabled:pointer-events-none disabled:opacity-45 select-none",
  {
    variants: {
      variant: {
        default:
          "bg-brand text-white hover:bg-brand-hover border border-transparent shadow-sm",
        primary:
          "bg-brand text-white hover:bg-brand-hover border border-transparent shadow-sm",
        secondary:
          "bg-surface-elevated text-ink hover:bg-surface-subtle border border-border",
        outline:
          "bg-transparent text-ink hover:bg-surface-elevated border border-border-strong",
        ghost:
          "bg-transparent text-ink-secondary hover:text-ink hover:bg-surface-elevated border border-transparent",
        destructive:
          "bg-destructive text-white hover:bg-red-700 border border-transparent",
        danger:
          "bg-destructive text-white hover:bg-red-700 border border-transparent",
      },
      size: {
        xs: "h-7 px-2.5 text-xs gap-1.5 rounded",
        sm: "h-8 px-3 text-xs gap-1.5 rounded-md",
        default: "h-9 px-3.5 text-[13px] gap-2 rounded-md",
        md: "h-9 px-3.5 text-[13px] gap-2 rounded-md",
        lg: "h-10 px-4 text-sm gap-2 rounded-md",
        icon: "h-8 w-8 rounded-md",
      },
    },
    defaultVariants: {
      variant: "secondary",
      size: "md",
    },
  }
);

export interface ButtonProps
  extends React.ButtonHTMLAttributes<HTMLButtonElement>,
    VariantProps<typeof buttonVariants> {
  asChild?: boolean;
  loading?: boolean;
}

const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  (
    {
      className,
      variant,
      size,
      asChild = false,
      loading = false,
      disabled,
      children,
      ...props
    },
    ref
  ) => {
    const Comp = asChild ? Slot : "button";
    return (
      <Comp
        className={cn(buttonVariants({ variant, size, className }))}
        ref={ref}
        disabled={disabled || loading}
        {...props}
      >
        {loading && <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" />}
        {children}
      </Comp>
    );
  }
);
Button.displayName = "Button";

export { Button, buttonVariants };
