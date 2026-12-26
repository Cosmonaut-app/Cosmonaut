import { Bookmark, Save } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { SavedQueryScope } from "@/lib/types";

type SaveQueryPopoverProps = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  name: string;
  onNameChange: (name: string) => void;
  scope: SavedQueryScope;
  onScopeChange: (scope: SavedQueryScope) => void;
  onSave: () => void;
};

/**
 * Name-and-scope form for saving the current query.
 *
 * Fully controlled: it owns no state of its own, so the toolbar remains the
 * single place that decides what "saving" means and this stays trivially
 * renderable in a test.
 */
export function SaveQueryPopover({
  open,
  onOpenChange,
  name,
  onNameChange,
  scope,
  onScopeChange,
  onSave,
}: SaveQueryPopoverProps) {
  return (
    <Popover open={open} onOpenChange={onOpenChange}>
      <PopoverTrigger asChild>
        <Button size="sm" variant="ghost" className="h-7 gap-1.5 text-xs">
          <Save className="h-3.5 w-3.5" />
          <span className="hidden sm:inline">Save</span>
        </Button>
      </PopoverTrigger>
      <PopoverContent className="w-72 p-3" align="start">
        <div className="space-y-3">
          <div className="text-sm font-medium">Save Query</div>
          <div className="space-y-2">
            <Input
              className="h-8 text-sm"
              placeholder="Query name"
              value={name}
              onChange={(event) => onNameChange(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") onSave();
                if (event.key === "Escape") onOpenChange(false);
              }}
              autoFocus
            />
            <Select
              value={scope}
              onValueChange={(value) => onScopeChange(value as SavedQueryScope)}
            >
              <SelectTrigger className="h-8 text-sm">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="collection">
                  <div className="flex items-center gap-2">
                    <Bookmark className="h-3 w-3 text-cosmic-cyan" />
                    <span>This Collection</span>
                  </div>
                </SelectItem>
                <SelectItem value="connection">
                  <div className="flex items-center gap-2">
                    <Bookmark className="h-3 w-3 text-cosmic-success" />
                    <span>Connection-wide</span>
                  </div>
                </SelectItem>
              </SelectContent>
            </Select>
          </div>
          <div className="flex justify-end gap-2">
            <Button size="sm" variant="ghost" className="h-7" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button size="sm" className="h-7" onClick={onSave}>
              Save
            </Button>
          </div>
        </div>
      </PopoverContent>
    </Popover>
  );
}
