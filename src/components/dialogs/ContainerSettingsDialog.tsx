/**
 * Settings for an existing container: time to live, geospatial configuration and
 * a read-only view of the partition key.
 *
 * Cosmos DB replaces a container wholesale, so saving reads the container first
 * and carries every other setting over — the sections planned next (indexing
 * policy, computed properties, container policies) slot in beside these without
 * changing that flow.
 */

import { Box, Loader2, RefreshCw, Settings2 } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { IndexingPolicyEditor } from "@/components/dialogs/IndexingPolicyEditor";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import * as commands from "@/lib/commands";
import {
  DEFAULT_TTL_SELECTION,
  hasSettingsChanges,
  MAX_TTL_SECONDS,
  MIN_TTL_SECONDS,
  partitionKeySummary,
  type TtlMode,
  type TtlSelection,
  ttlSelectionFromSettings,
  ttlToDefaultTtl,
  validateTtl,
} from "@/lib/containerSettings";
import type { ContainerIdentifier, ContainerSettings, GeospatialType } from "@/lib/types";

interface ContainerSettingsDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  container: ContainerIdentifier;
  onComplete?: () => void;
}

const TTL_CHOICES: { mode: TtlMode; label: string }[] = [
  { mode: "off", label: "Off" },
  { mode: "on_no_default", label: "On (no default)" },
  { mode: "on", label: "On" },
];

const GEOSPATIAL_CHOICES: { type: GeospatialType; label: string; hint: string }[] = [
  { type: "geography", label: "Geography", hint: "Coordinates on the earth's surface" },
  { type: "geometry", label: "Geometry", hint: "Coordinates on a flat plane" },
];

/** A labelled row of mutually exclusive buttons, used by both settings. */
function ChoiceRow<T extends string>({
  name,
  value,
  options,
  onChange,
  disabled,
}: {
  name: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
  disabled?: boolean;
}) {
  return (
    <div className="flex gap-2" role="radiogroup" aria-labelledby={`${name}-label`}>
      {options.map((option) => (
        <Button
          key={option.value}
          type="button"
          role="radio"
          aria-checked={value === option.value}
          variant={value === option.value ? "default" : "bezel"}
          size="sm"
          className="flex-1"
          disabled={disabled}
          onClick={() => onChange(option.value)}
        >
          {option.label}
        </Button>
      ))}
    </div>
  );
}

export function ContainerSettingsDialog({
  open,
  onOpenChange,
  container,
  onComplete,
}: ContainerSettingsDialogProps) {
  const [settings, setSettings] = useState<ContainerSettings | null>(null);
  const [ttl, setTtl] = useState<TtlSelection>(DEFAULT_TTL_SELECTION);
  const [geospatialType, setGeospatialType] = useState<GeospatialType>("geography");

  const applyLoaded = (loaded: ContainerSettings) => {
    setSettings(loaded);
    setTtl(ttlSelectionFromSettings(loaded.default_ttl));
    setGeospatialType(loaded.geospatial_type);
  };

  const loadSettings = useAsyncAction(
    async () => {
      const loaded = await commands.getContainerSettings(container);
      applyLoaded(loaded);
      return loaded;
    },
    { errorMessage: "Failed to load container settings" },
  );

  const saveSettings = useAsyncAction(
    async () => {
      const saved = await commands.updateContainerSettings({
        connection_id: container.connection_id,
        database: container.database,
        container: container.container,
        default_ttl: ttlToDefaultTtl(ttl),
        geospatial_type: geospatialType,
      });
      applyLoaded(saved);
      return saved;
    },
    { errorMessage: "Failed to save container settings" },
  );

  // `loadSettings.run` is stable by design, so the container it closes over must be
  // listed explicitly or the dialog would keep showing the previous container.
  useEffect(() => {
    if (!open) return;
    setSettings(null);
    void loadSettings.run();
  }, [open, loadSettings.run]);

  const ttlError = validateTtl(ttl);
  const isDirty = settings ? hasSettingsChanges(settings, ttl, geospatialType) : false;
  const isBusy = loadSettings.isPending || saveSettings.isPending;

  const handleSave = async () => {
    if (ttlError) {
      toast.error(ttlError);
      return;
    }
    const saved = await saveSettings.run();
    // On failure the hook has already reported it; the form keeps the edit so it
    // can be corrected and retried.
    if (!saved) return;
    toast.success("Container settings saved");
    onComplete?.();
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <Settings2 className="h-4 w-4 text-muted-foreground" />
            Container Settings
          </DialogTitle>
          <DialogDescription>
            {container.database} / {container.container}
          </DialogDescription>
        </DialogHeader>

        <Tabs defaultValue="settings">
          <TabsList>
            <TabsTrigger value="settings">Settings</TabsTrigger>
            <TabsTrigger value="indexing">Indexing Policy</TabsTrigger>
          </TabsList>

          <TabsContent value="settings">
            {!settings ? (
              <div className="py-8 text-center text-sm text-muted-foreground">
                {loadSettings.isPending ? "Loading container settings..." : "No settings loaded."}
              </div>
            ) : (
              <div className="space-y-5 py-2">
                <div className="space-y-2">
                  <Label id="ttl-label">Time to Live</Label>
                  <ChoiceRow
                    name="ttl"
                    value={ttl.mode}
                    options={TTL_CHOICES.map(({ mode, label }) => ({ value: mode, label }))}
                    onChange={(mode) => setTtl((prev) => ({ ...prev, mode }))}
                    disabled={isBusy}
                  />
                  {ttl.mode === "on" && (
                    <div className="space-y-1">
                      <Label htmlFor="ttl-seconds" className="text-xs text-muted-foreground">
                        Default expiry (seconds)
                      </Label>
                      <Input
                        id="ttl-seconds"
                        type="number"
                        min={MIN_TTL_SECONDS}
                        max={MAX_TTL_SECONDS}
                        disabled={isBusy}
                        aria-invalid={ttlError ? true : undefined}
                        aria-describedby={ttlError ? "ttl-error" : undefined}
                        value={Number.isFinite(ttl.seconds) ? ttl.seconds : ""}
                        onChange={(e) =>
                          setTtl((prev) => ({
                            ...prev,
                            seconds:
                              e.target.value.trim() === "" ? Number.NaN : Number(e.target.value),
                          }))
                        }
                      />
                    </div>
                  )}
                  {ttlError ? (
                    <p id="ttl-error" role="alert" className="text-xs text-destructive">
                      {ttlError}
                    </p>
                  ) : (
                    <p className="text-xs text-muted-foreground">
                      {ttl.mode === "off"
                        ? "Documents never expire."
                        : ttl.mode === "on_no_default"
                          ? "Documents expire only when they carry their own ttl field."
                          : "Documents expire after this many seconds unless they carry their own ttl field."}
                    </p>
                  )}
                </div>

                <div className="space-y-2">
                  <Label id="geospatial-label">Geospatial Configuration</Label>
                  <ChoiceRow
                    name="geospatial"
                    value={geospatialType}
                    options={GEOSPATIAL_CHOICES.map(({ type, label }) => ({ value: type, label }))}
                    onChange={setGeospatialType}
                    disabled={isBusy}
                  />
                  <p className="text-xs text-muted-foreground">
                    {GEOSPATIAL_CHOICES.find((choice) => choice.type === geospatialType)?.hint}
                  </p>
                </div>

                <div className="space-y-1">
                  <Label>Partition key</Label>
                  <div className="flex flex-wrap items-center gap-2">
                    {settings.partition_key_paths.length === 0 ? (
                      <span className="text-sm text-muted-foreground">—</span>
                    ) : (
                      settings.partition_key_paths.map((path) => (
                        <span
                          key={path}
                          className="inline-flex items-center gap-1 rounded-control-sm border px-2 py-1 font-mono text-xs"
                        >
                          <Box className="h-3 w-3 text-muted-foreground" />
                          {path}
                        </span>
                      ))
                    )}
                  </div>
                  <p className="text-xs text-muted-foreground">{partitionKeySummary(settings)}</p>
                </div>

                <div className="flex justify-end gap-2">
                  <Button
                    variant="bezel"
                    onClick={() => void loadSettings.run()}
                    disabled={isBusy}
                    aria-label="Reload"
                  >
                    <RefreshCw
                      className={`h-4 w-4 ${loadSettings.isPending ? "animate-spin" : ""}`}
                    />
                    Reload
                  </Button>
                  <Button onClick={handleSave} disabled={isBusy || !settings || !isDirty}>
                    {saveSettings.isPending ? (
                      <>
                        <Loader2 className="h-4 w-4 animate-spin mr-2" />
                        Saving...
                      </>
                    ) : (
                      "Save"
                    )}
                  </Button>
                </div>
              </div>
            )}
          </TabsContent>

          <TabsContent value="indexing">
            {/* Each tab loads its own data, so opening Settings does not pay for
                a policy read the user may never look at. */}
            <IndexingPolicyEditor container={container} active={open} onSaved={onComplete} />
          </TabsContent>
        </Tabs>
      </DialogContent>
    </Dialog>
  );
}
