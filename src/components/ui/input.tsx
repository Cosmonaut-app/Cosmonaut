import type * as React from "react";

import { cn } from "@/lib/utils";

function Input({ className, type, ...props }: React.ComponentProps<"input">) {
  return (
    <input
      type={type}
      data-slot="input"
      className={cn(
        "file:text-foreground placeholder:text-muted-foreground selection:bg-primary selection:text-primary-foreground border-input h-[var(--h-control)] w-full min-w-0 rounded-control-sm border bg-card px-2 text-[13px] shadow-[inset_0_1px_1px_rgba(0,0,0,0.06)] transition-[color,box-shadow] outline-none file:inline-flex file:border-0 file:bg-transparent file:text-[13px] file:font-medium disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-40 dark:bg-black/20 dark:shadow-[inset_0_1px_1px_rgba(0,0,0,0.3)]",
        "focus-visible:border-ring focus-visible:ring-ring/60 focus-visible:ring-[3px]",
        "aria-invalid:ring-destructive/30 aria-invalid:border-destructive",
        className,
      )}
      {...props}
    />
  );
}

export { Input };
