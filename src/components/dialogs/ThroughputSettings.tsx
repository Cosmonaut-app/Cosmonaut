/**
 * Throughput picker shared by every provisioning surface (new database, new
 * container), so the limits, the cost estimate and the autoscale explanation stay
 * identical wherever RU/s are chosen.
 *
 * Fully controlled: the parent owns the `ThroughputSelection` and decides whether
 * throughput is provisioned at all. Both modes keep their own RU/s value so that
 * toggling Autoscale ↔ Manual and back does not discard what was typed.
 */

import { ExternalLink } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  AUTOSCALE_MAX_MAX_RUS,
  AUTOSCALE_MIN_FACTOR,
  AUTOSCALE_MIN_MAX_RUS,
  AUTOSCALE_STEP_RUS,
  autoscaleMinRus,
  CAPACITY_CALCULATOR_URL,
  MANUAL_MAX_RUS,
  MANUAL_MIN_RUS,
  MANUAL_STEP_RUS,
  type ThroughputMode,
  type ThroughputSelection,
  throughputCostSummary,
  validateThroughput,
} from "@/lib/throughput";

interface ThroughputSettingsProps {
  value: ThroughputSelection;
  onChange: (value: ThroughputSelection) => void;
  /** Prefix for the generated element ids so two instances can coexist on a page. */
  idPrefix?: string;
  /** Label above the mode toggle, e.g. "Database throughput". */
  label?: string;
  disabled?: boolean;
}

export function ThroughputSettings({
  value,
  onChange,
  idPrefix = "throughput",
  label = "Throughput",
  disabled = false,
}: ThroughputSettingsProps) {
  const error = validateThroughput(value);
  const summary = throughputCostSummary(value);
  const rusFieldId = `${idPrefix}-rus`;
  const errorId = `${idPrefix}-error`;

  const setMode = (mode: ThroughputMode) => onChange({ ...value, mode });

  // An emptied field parses as NaN, which validation reports rather than silently
  // coercing to 0 — otherwise clearing the input would look like a valid value.
  const setRus = (raw: string) => {
    const parsed = raw.trim() === "" ? Number.NaN : Number(raw);
    onChange(
      value.mode === "manual"
        ? { ...value, manualRus: parsed }
        : { ...value, autoscaleMaxRus: parsed },
    );
  };

  return (
    <div className="space-y-2">
      <Label id={`${idPrefix}-label`}>
        {label} ({value.mode === "autoscale" ? "autoscale" : "manual"})
      </Label>

      <div className="flex gap-2" role="radiogroup" aria-labelledby={`${idPrefix}-label`}>
        {(["autoscale", "manual"] as const).map((mode) => (
          <Button
            key={mode}
            type="button"
            role="radio"
            aria-checked={value.mode === mode}
            variant={value.mode === mode ? "default" : "bezel"}
            size="sm"
            className="flex-1 capitalize"
            disabled={disabled}
            onClick={() => setMode(mode)}
          >
            {mode}
          </Button>
        ))}
      </div>

      {value.mode === "autoscale" ? (
        <>
          <p className="text-xs text-muted-foreground">
            Throughput automatically scales up to the maximum value you select, from a minimum of{" "}
            {100 / AUTOSCALE_MIN_FACTOR}% of that value.
          </p>
          <div className="flex items-end gap-2">
            <div className="space-y-1">
              <Label htmlFor={`${idPrefix}-min`} className="text-xs text-muted-foreground">
                Minimum RU/s
              </Label>
              <Input
                id={`${idPrefix}-min`}
                readOnly
                aria-readonly="true"
                tabIndex={-1}
                className="w-24 bg-muted/50"
                value={
                  Number.isFinite(value.autoscaleMaxRus)
                    ? autoscaleMinRus(value.autoscaleMaxRus)
                    : ""
                }
              />
            </div>
            <span className="pb-2 text-xs text-muted-foreground">x {AUTOSCALE_MIN_FACTOR} =</span>
            <div className="flex-1 space-y-1">
              <Label htmlFor={rusFieldId} className="text-xs text-muted-foreground">
                Maximum RU/s
              </Label>
              <Input
                id={rusFieldId}
                type="number"
                min={AUTOSCALE_MIN_MAX_RUS}
                max={AUTOSCALE_MAX_MAX_RUS}
                step={AUTOSCALE_STEP_RUS}
                disabled={disabled}
                aria-invalid={error ? true : undefined}
                aria-describedby={error ? errorId : undefined}
                value={Number.isFinite(value.autoscaleMaxRus) ? value.autoscaleMaxRus : ""}
                onChange={(e) => setRus(e.target.value)}
              />
            </div>
          </div>
        </>
      ) : (
        <div className="space-y-1">
          <Label htmlFor={rusFieldId} className="text-xs text-muted-foreground">
            Required RU/s
          </Label>
          <Input
            id={rusFieldId}
            type="number"
            min={MANUAL_MIN_RUS}
            max={MANUAL_MAX_RUS}
            step={MANUAL_STEP_RUS}
            disabled={disabled}
            aria-invalid={error ? true : undefined}
            aria-describedby={error ? errorId : undefined}
            value={Number.isFinite(value.manualRus) ? value.manualRus : ""}
            onChange={(e) => setRus(e.target.value)}
          />
        </div>
      )}

      {error ? (
        <p id={errorId} role="alert" className="text-xs text-destructive">
          {error}
        </p>
      ) : (
        summary && <p className="text-xs text-muted-foreground">{summary}</p>
      )}

      <a
        href={CAPACITY_CALCULATOR_URL}
        target="_blank"
        rel="noreferrer"
        className="inline-flex items-center gap-1 text-xs text-primary hover:underline"
      >
        Estimate your required RU/s with capacity calculator
        <ExternalLink className="h-3 w-3" />
      </a>
    </div>
  );
}
