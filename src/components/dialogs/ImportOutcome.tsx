import { formatDuration } from "@/lib/format";
import { buildFailureExplanations } from "@/lib/importDiagnostics";
import type { ImportResult } from "@/lib/types";

const MAX_LISTED_ERRORS = 20;

/**
 * Result summary for any operation that writes documents — import, recreate,
 * and duplicate all return the same `ImportResult`.
 *
 * Previously each of those panels rendered its own near-identical copy of this
 * markup, and they had drifted: only the duplicate panel showed the "Likely
 * causes" breakdown, so an import that failed on 500 documents gave the user a
 * raw error list and no explanation. One component keeps the three in step.
 */
export function ImportOutcome({ result }: { result: ImportResult }) {
  const explanations = buildFailureExplanations(result.errors);
  const hasFailures = result.failed_count > 0;

  return (
    <div className="rounded-md bg-muted/40 p-3">
      {result.aborted && (
        <div className="mb-1 text-sm font-medium text-orange-500">
          ⨯ Cancelled — documents already written were kept
        </div>
      )}

      <div className="text-sm text-cosmic-success">
        ✓ Imported: <span className="font-medium">{result.imported_count.toLocaleString()}</span>
      </div>

      {hasFailures && (
        <div className="text-sm text-destructive">
          ✗ Failed: <span className="font-medium">{result.failed_count.toLocaleString()}</span>
        </div>
      )}

      <div className="text-xs text-muted-foreground">
        {result.request_charge.toFixed(2)} RU • {formatDuration(result.duration_ms)}
      </div>

      {result.backup_path && (
        <div className="mt-2 rounded-md bg-orange-500/10 p-2 text-xs">
          <div className="mb-1 font-medium">
            Not every document was restored. The backup is kept.
          </div>
          <div className="select-text break-all font-mono">{result.backup_path}</div>
          <div className="mt-1 text-muted-foreground">
            Fix the cause, then use Import Documents with this file. Delete it when you no longer
            need it.
          </div>
        </div>
      )}

      {explanations.length > 0 && (
        <div className="mt-2 rounded-md bg-destructive/10 p-2 text-xs text-destructive">
          <div className="font-medium mb-1">Likely causes</div>
          {explanations.map((reason) => (
            <div key={reason}>• {reason}</div>
          ))}
        </div>
      )}

      {result.errors.length > 0 && (
        <div className="mt-2 max-h-32 overflow-auto rounded-md border border-destructive/30 bg-background/60 p-2 text-xs text-destructive">
          {result.errors.slice(0, MAX_LISTED_ERRORS).map((error) => (
            <div key={error}>{error}</div>
          ))}
          {result.errors.length > MAX_LISTED_ERRORS && (
            <div className="mt-1 italic">
              ...and {(result.errors.length - MAX_LISTED_ERRORS).toLocaleString()} more
            </div>
          )}
        </div>
      )}
    </div>
  );
}
