import { Settings2 } from "lucide-react";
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
import type { QueryTab } from "@/lib/types";

type QueryOptionsPopoverProps = {
  tab: QueryTab;
  onChange: (updates: Partial<QueryTab>) => void;
};

/**
 * Per-tab query settings: partition key selection and value, cross-partition
 * toggle, and result limit.
 *
 * Takes the tab plus a single `onChange` rather than a callback per field, so
 * adding a setting does not widen the component's contract.
 */
export function QueryOptionsPopover({ tab, onChange }: QueryOptionsPopoverProps) {
  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button size="sm" variant="ghost" className="h-7 gap-1.5 text-xs">
          <Settings2 className="h-3.5 w-3.5" />
          <span className="hidden lg:inline">Options</span>
        </Button>
      </PopoverTrigger>
      <PopoverContent className="w-80 p-3" align="end">
        <div className="space-y-4">
          <div className="text-sm font-medium">Query Options</div>

          <div className="space-y-2">
            <div className="text-xs font-medium text-muted-foreground">Partition Key</div>
            {tab.partitionKeyPaths.length > 1 && (
              <Select
                value={tab.selectedPartitionKeyPath ?? ""}
                onValueChange={(v) => onChange({ selectedPartitionKeyPath: v })}
              >
                <SelectTrigger className="h-8 text-sm">
                  <SelectValue placeholder="Select path" />
                </SelectTrigger>
                <SelectContent>
                  {tab.partitionKeyPaths.map((path) => (
                    <SelectItem key={path} value={path}>
                      <span className="font-mono text-xs">{path}</span>
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
            {tab.partitionKeyPaths.length === 1 && (
              <div className="text-xs font-mono text-muted-foreground bg-muted px-2 py-1 rounded">
                {tab.partitionKeyPaths[0]}
              </div>
            )}
            <div className="flex items-center gap-2">
              <Input
                className="h-8 text-sm flex-1 font-mono"
                placeholder={
                  tab.useCrossPartition ? "Cross-partition query" : "Partition key value"
                }
                value={tab.partitionKeyValue}
                onChange={(e) => onChange({ partitionKeyValue: e.target.value })}
                disabled={tab.useCrossPartition}
              />
            </div>
            <label className="flex items-center gap-2 text-sm cursor-pointer select-none">
              <input
                type="checkbox"
                className="h-4 w-4 rounded border-input accent-primary"
                checked={tab.useCrossPartition}
                onChange={(e) => onChange({ useCrossPartition: e.target.checked })}
              />
              <span>Cross-partition query</span>
              <span className="text-xs text-muted-foreground">(higher RU cost)</span>
            </label>
          </div>

          <div className="space-y-2">
            <div className="text-xs font-medium text-muted-foreground">Result Limit</div>
            <Select
              value={String(tab.maxItems)}
              onValueChange={(v) => onChange({ maxItems: Number(v) })}
            >
              <SelectTrigger className="h-8 text-sm">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="10">10 items</SelectItem>
                <SelectItem value="25">25 items</SelectItem>
                <SelectItem value="50">50 items</SelectItem>
                <SelectItem value="100">100 items</SelectItem>
                <SelectItem value="250">250 items</SelectItem>
                <SelectItem value="500">500 items</SelectItem>
                <SelectItem value="1000">1000 items</SelectItem>
              </SelectContent>
            </Select>
          </div>
        </div>
      </PopoverContent>
    </Popover>
  );
}
