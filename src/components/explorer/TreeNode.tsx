import { ChevronDown, ChevronRight, Loader2 } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

interface TreeNodeProps {
  icon: ReactNode;
  label: string;
  sublabel?: string;
  trailing?: ReactNode;
  isExpandable?: boolean;
  isExpanded?: boolean;
  isLoading?: boolean;
  onClick?: () => void;
  onDoubleClick?: () => void;
  onContextMenu?: (e: React.MouseEvent) => void;
  level: number;
  highlight?: boolean;
  children?: ReactNode;
}

export function TreeNode({
  icon,
  label,
  sublabel,
  trailing,
  isExpandable,
  isExpanded,
  isLoading,
  onClick,
  onDoubleClick,
  onContextMenu,
  level,
  highlight,
  children,
}: TreeNodeProps) {
  return (
    <div>
      <button
        type="button"
        className={cn(
          "group relative flex h-[26px] w-full cursor-pointer items-center gap-2 rounded-control px-2 text-left transition-colors select-none",
          highlight
            ? "bg-sidebar-accent text-sidebar-accent-foreground"
            : "text-sidebar-foreground hover:bg-foreground/[0.04]",
        )}
        style={{ paddingLeft: `${level * 16 + 12}px` }}
        onClick={onClick}
        onDoubleClick={onDoubleClick}
        onContextMenu={onContextMenu}
      >
        {isExpandable ? (
          isLoading ? (
            <Loader2 className="h-3 w-3 shrink-0 animate-spin text-primary" />
          ) : isExpanded ? (
            <ChevronDown className="h-3 w-3 shrink-0 text-muted-foreground/70 transition-transform" />
          ) : (
            <ChevronRight className="h-3 w-3 shrink-0 text-muted-foreground/70 transition-transform" />
          )
        ) : (
          <span className="w-3 shrink-0" />
        )}
        <span className="shrink-0">{icon}</span>
        <span className={cn("truncate text-[13px] leading-tight", highlight && "font-medium")}>
          {label}
        </span>
        {sublabel && (
          <span className="ml-1 truncate text-[10px] text-muted-foreground/70">{sublabel}</span>
        )}
        {trailing && (
          <span className="ml-auto shrink-0 pl-2 font-mono text-[10px] text-muted-foreground/60">
            {trailing}
          </span>
        )}
      </button>
      {children}
    </div>
  );
}
