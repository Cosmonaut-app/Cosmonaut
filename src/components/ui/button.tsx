import { cva, type VariantProps } from "class-variance-authority";
import { Slot } from "radix-ui";
import * as React from "react";

import { cn } from "@/lib/utils";

const buttonVariants = cva(
  "inline-flex items-center justify-center gap-1.5 whitespace-nowrap rounded-control text-[13px] font-medium transition-[background-color,box-shadow] disabled:pointer-events-none disabled:opacity-40 [&_svg]:pointer-events-none [&_svg:not([class*='size-'])]:size-3.5 shrink-0 [&_svg]:shrink-0 outline-none focus-visible:ring-ring/60 focus-visible:ring-[3px]",
  {
    variants: {
      variant: {
        // Filled accent. Reserve for the single primary action in a view.
        default: "bg-primary text-primary-foreground hover:brightness-110 active:brightness-95",
        // The standard macOS push button: hairline border, faint vertical
        // gradient, one-pixel lift. This is the default choice, not `default`.
        bezel:
          "border border-border bg-gradient-to-b from-white/80 to-white/40 text-foreground shadow-[0_1px_1px_rgba(0,0,0,0.05)] hover:from-white/95 hover:to-white/60 active:from-black/5 active:to-black/5 dark:from-white/12 dark:to-white/5 dark:hover:from-white/16 dark:hover:to-white/8 dark:active:from-black/20 dark:active:to-black/20",
        destructive: "bg-destructive text-white hover:brightness-110 active:brightness-95",
        secondary: "bg-secondary text-secondary-foreground hover:brightness-105",
        ghost: "hover:bg-accent hover:text-accent-foreground",
        link: "text-primary underline-offset-4 hover:underline",
      },
      size: {
        sm: "h-[var(--h-control-sm)] rounded-control-sm px-2 text-[11px] [&_svg:not([class*='size-'])]:size-3",
        default: "h-[var(--h-control)] px-3",
        lg: "h-[var(--h-control-lg)] px-4",
        icon: "size-[var(--h-control)]",
        "icon-sm":
          "size-[var(--h-control-sm)] rounded-control-sm [&_svg:not([class*='size-'])]:size-3",
        "icon-lg": "size-[var(--h-control-lg)]",
      },
    },
    defaultVariants: {
      variant: "bezel",
      size: "default",
    },
  },
);

const Button = React.forwardRef<
  HTMLButtonElement,
  React.ComponentProps<"button"> &
    VariantProps<typeof buttonVariants> & {
      asChild?: boolean;
    }
>(({ className, variant = "bezel", size = "default", asChild = false, ...props }, ref) => {
  const Comp = asChild ? Slot.Root : "button";

  return (
    <Comp
      ref={ref}
      data-slot="button"
      data-variant={variant}
      data-size={size}
      className={cn(buttonVariants({ variant, size, className }))}
      {...props}
    />
  );
});
Button.displayName = "Button";

export { Button, buttonVariants };
