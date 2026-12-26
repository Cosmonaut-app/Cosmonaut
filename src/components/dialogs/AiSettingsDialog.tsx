import { Loader2 } from "lucide-react";
import { useEffect, useState } from "react";
import { AiSettingsForm } from "@/components/editor/AiSettingsForm";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import * as commands from "@/lib/commands";
import type { AiSettingsInfo } from "@/lib/types";

interface AiSettingsDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/**
 * AI Query settings, reachable from the main toolbar so they can be changed
 * without a container open.
 */
export function AiSettingsDialog({ open, onOpenChange }: AiSettingsDialogProps) {
  // undefined: not loaded yet; null: nothing configured.
  const [settings, setSettings] = useState<AiSettingsInfo | null | undefined>(undefined);

  const load = useAsyncAction(
    async () => {
      const loaded = await commands.getAiSettings();
      setSettings(loaded);
      return loaded;
    },
    { errorMessage: "Failed to load AI settings" },
  );

  // Read fresh on every opening; the popover may have changed them since.
  // biome-ignore lint/correctness/useExhaustiveDependencies: load once per opening
  useEffect(() => {
    if (open) {
      setSettings(undefined);
      void load.run();
    }
  }, [open]);

  const close = () => onOpenChange(false);

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>AI Query settings</DialogTitle>
          <DialogDescription>
            The model AI Query uses to write queries. Keys are stored on this machine only.
          </DialogDescription>
        </DialogHeader>
        {settings === undefined ? (
          load.error && !load.isPending ? (
            <div className="flex items-center justify-between gap-2 text-xs text-destructive">
              <span>{load.error}</span>
              <Button size="sm" variant="bezel" onClick={() => void load.run()}>
                Retry
              </Button>
            </div>
          ) : (
            <div className="flex items-center gap-2 text-xs text-muted-foreground">
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
              Loading AI settings…
            </div>
          )
        ) : (
          <AiSettingsForm settings={settings} onSaved={close} onRemoved={close} onCancel={close} />
        )}
      </DialogContent>
    </Dialog>
  );
}
