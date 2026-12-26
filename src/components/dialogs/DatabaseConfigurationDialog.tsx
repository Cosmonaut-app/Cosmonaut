import { Activity, Database, KeyRound, Lock, RefreshCw, Server } from "lucide-react";
import { useEffect, useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { ScrollArea } from "@/components/ui/scroll-area";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import * as commands from "@/lib/commands";
import {
  AUTOSCALE_MIN_FACTOR,
  selectionFromConfig,
  throughputCostSummary,
  throughputRangeLabel,
} from "@/lib/throughput";
import type {
  ContainerConfigurationReview,
  ContainerThroughputSource,
  DatabaseConfigurationReview,
  ThroughputConfig,
} from "@/lib/types";

interface DatabaseConfigurationDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  connectionId: string;
  database: string;
}

function formatThroughput(throughput?: ThroughputConfig | null) {
  if (!throughput) return "No dedicated offer";
  if (throughput.type === "autoscale")
    return `Autoscale ${throughput.max_rus.toLocaleString()} RU/s`;
  return `Manual ${throughput.rus.toLocaleString()} RU/s`;
}

function sourceLabel(source: ContainerThroughputSource) {
  if (source === "dedicated") return "Dedicated";
  if (source === "shared_database") return "Shared database";
  return "No offer";
}

function sourceClassName(source: ContainerThroughputSource) {
  if (source === "dedicated") {
    return "border-cosmic-cyan/40 bg-cosmic-cyan/10 text-cosmic-cyan";
  }
  if (source === "shared_database") {
    return "border-cosmic-teal/40 bg-cosmic-teal/10 text-cosmic-teal";
  }
  return "border-muted-foreground/30 bg-muted text-muted-foreground";
}

function ttlLabel(ttl?: number | null) {
  if (ttl === undefined || ttl === null) return "Off";
  if (ttl === -1) return "On, no default expiry";
  return `${ttl.toLocaleString()}s`;
}

function ContainerReviewRow({ container }: { container: ContainerConfigurationReview }) {
  const encryptedPathCount = container.client_encryption_policy?.included_paths.length ?? 0;

  return (
    <div className="grid gap-3 border-b py-3 last:border-b-0 md:grid-cols-[minmax(0,1.2fr)_minmax(0,1fr)_minmax(0,1fr)]">
      <div className="min-w-0">
        <div className="flex min-w-0 items-center gap-2">
          <Server className="h-3.5 w-3.5 shrink-0 text-cosmic-violet" />
          <div className="truncate text-sm font-medium" title={container.id}>
            {container.id}
          </div>
          {encryptedPathCount > 0 && (
            <Badge
              variant="outline"
              className="border-amber-500/30 bg-amber-500/10 text-[10px] text-amber-700 dark:text-amber-300"
            >
              <Lock className="h-3 w-3" />
              AE
            </Badge>
          )}
        </div>
        <div className="mt-1 truncate text-xs text-muted-foreground">
          {container.partition_key_paths.join(", ") || "No partition key metadata"}
        </div>
      </div>

      <div className="min-w-0 space-y-1 text-xs">
        <Badge variant="outline" className={sourceClassName(container.throughput_source)}>
          {sourceLabel(container.throughput_source)}
        </Badge>
        <div className="truncate text-muted-foreground">
          {container.throughput_source === "shared_database"
            ? "Uses database throughput"
            : formatThroughput(container.throughput)}
        </div>
      </div>

      <div className="grid grid-cols-2 gap-x-3 gap-y-1 text-xs text-muted-foreground">
        <div>TTL: {ttlLabel(container.default_ttl)}</div>
        <div>Unique keys: {container.unique_key_count}</div>
        <div>
          Index: {container.indexing_mode ?? "default"}
          {container.automatic_indexing === false ? " manual" : ""}
        </div>
        <div>
          Paths: {container.included_path_count}/{container.excluded_path_count}
        </div>
      </div>
    </div>
  );
}

export function DatabaseConfigurationDialog({
  open,
  onOpenChange,
  connectionId,
  database,
}: DatabaseConfigurationDialogProps) {
  const [review, setReview] = useState<DatabaseConfigurationReview | null>(null);

  const loadReview = useAsyncAction(
    async () => {
      const result = await commands.reviewDatabaseConfiguration(connectionId, database);
      setReview(result);
      return result;
    },
    { errorMessage: "Failed to review database configuration" },
  );

  // `loadReview.run` is stable by design, so the identifiers it closes over must
  // be listed explicitly or the dialog would keep showing a stale database.
  useEffect(() => {
    if (!open) return;
    setReview(null);
    void loadReview.run();
  }, [open, loadReview.run]);

  // A database-level offer is what makes throughput shared, so it decides the mode
  // even before any container has been created against it.
  const hasSharedThroughput =
    !!review?.throughput || (review?.shared_throughput_container_count ?? 0) > 0;
  const databaseThroughput = review?.throughput ?? null;
  const costSummary = databaseThroughput
    ? throughputCostSummary(selectionFromConfig(databaseThroughput))
    : null;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-3xl">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <Database className="h-4 w-4 text-cosmic-cyan" />
            Database Configuration
          </DialogTitle>
          <DialogDescription>{database}</DialogDescription>
        </DialogHeader>

        <div className="grid gap-3 md:grid-cols-3">
          <div className="rounded-md border p-3">
            <div className="mb-1 flex items-center gap-2 text-xs text-muted-foreground">
              <Activity className="h-3.5 w-3.5" />
              Database throughput
            </div>
            <div className="text-sm font-medium">
              {loadReview.isPending && !review
                ? "Loading..."
                : formatThroughput(databaseThroughput)}
            </div>
            {databaseThroughput && (
              <div className="mt-1 text-xs text-muted-foreground">
                {throughputRangeLabel(databaseThroughput)}
              </div>
            )}
          </div>
          <div className="rounded-md border p-3">
            <div className="mb-1 text-xs text-muted-foreground">Containers</div>
            <div className="text-sm font-medium">{review?.container_count ?? "-"}</div>
          </div>
          <div className="rounded-md border p-3">
            <div className="mb-1 flex items-center gap-2 text-xs text-muted-foreground">
              <KeyRound className="h-3.5 w-3.5" />
              Throughput mode
            </div>
            <div className="text-sm font-medium">
              {hasSharedThroughput ? "Shared database throughput" : "Container throughput"}
            </div>
          </div>
        </div>

        {review && (
          <div className="rounded-md border p-3 text-xs text-muted-foreground">
            {databaseThroughput ? (
              <>
                <p>
                  {databaseThroughput.type === "autoscale"
                    ? `Throughput is provisioned on the database and shared by every container in it. It scales up to the maximum, from a minimum of ${100 / AUTOSCALE_MIN_FACTOR}% of that value.`
                    : "Throughput is provisioned on the database and shared by every container in it, at a fixed rate."}
                </p>
                {costSummary && <p className="mt-1">{costSummary}</p>}
              </>
            ) : (
              <p>
                No throughput is provisioned on this database. Each container carries its own offer,
                or the account is serverless.
              </p>
            )}
          </div>
        )}

        {review && (
          <div className="flex flex-wrap gap-2">
            <Badge variant="outline">
              Shared: {review.shared_throughput_container_count.toLocaleString()}
            </Badge>
            <Badge variant="outline">
              Dedicated: {review.dedicated_throughput_container_count.toLocaleString()}
            </Badge>
          </div>
        )}

        <ScrollArea className="max-h-[48vh] rounded-md border px-3">
          {review?.containers.map((container) => (
            <ContainerReviewRow key={container.id} container={container} />
          ))}
          {!loadReview.isPending && review?.containers.length === 0 && (
            <div className="py-8 text-center text-sm text-muted-foreground">
              No containers found.
            </div>
          )}
          {loadReview.isPending && !review && (
            <div className="py-8 text-center text-sm text-muted-foreground">
              Reviewing database configuration...
            </div>
          )}
        </ScrollArea>

        <DialogFooter>
          <Button
            variant="bezel"
            onClick={() => void loadReview.run()}
            disabled={loadReview.isPending}
          >
            <RefreshCw className={`h-4 w-4 ${loadReview.isPending ? "animate-spin" : ""}`} />
            Refresh
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
