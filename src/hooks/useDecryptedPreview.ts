import { useEffect, useState } from "react";
import { getDecryptedDocumentPreview } from "@/lib/commands";
import { formatError } from "@/lib/errors";
import type { DecryptedDocumentPreview } from "@/lib/types";

export type PreviewStatus = "idle" | "loading" | "ready" | "error";
export type PreviewMode = "raw" | "decrypted";

export type DecryptedPreviewState = {
  preview: DecryptedDocumentPreview | null;
  status: PreviewStatus;
  error: string | null;
  mode: PreviewMode;
  setMode: (mode: PreviewMode) => void;
};

export type DecryptedPreviewRequest = {
  connectionId: string;
  database: string;
  container: string;
  /** Document id; a point read is impossible without a string id. */
  documentId: string;
  /** Partition key value resolved from the document body. */
  partitionKeyValue: string;
  /** Whether the container declares a client encryption policy. */
  isEncryptedContainer: boolean;
  /** Whether the connection has a Key Vault key configured. */
  hasDecryptionProfile: boolean;
};

const MISSING_ID_MESSAGE =
  "The selected result does not include a string id, so Cosmonaut can't point-read a decrypted preview.";
const MISSING_PARTITION_KEY_MESSAGE =
  "The selected result does not expose the partition key value, so Cosmonaut can't point-read a decrypted preview.";

/**
 * Fetches a decrypted preview for the selected document.
 *
 * A point read is the only way to get plaintext back, so this needs both a
 * string id and a resolvable partition key. When either is missing it reports
 * why rather than issuing a request that would fail server-side.
 *
 * Extracted from `DocumentViewer`, where it was a 74-line effect driving four
 * pieces of state. In-flight requests are cancelled on change so a slow preview
 * for a previously selected document cannot overwrite the current one.
 */
export function useDecryptedPreview(
  request: DecryptedPreviewRequest | null,
): DecryptedPreviewState {
  const [preview, setPreview] = useState<DecryptedDocumentPreview | null>(null);
  const [status, setStatus] = useState<PreviewStatus>("idle");
  const [error, setError] = useState<string | null>(null);
  const [mode, setMode] = useState<PreviewMode>("raw");

  const connectionId = request?.connectionId;
  const database = request?.database;
  const container = request?.container;
  const documentId = request?.documentId;
  const partitionKeyValue = request?.partitionKeyValue;
  const isEncryptedContainer = request?.isEncryptedContainer ?? false;
  const hasDecryptionProfile = request?.hasDecryptionProfile ?? false;

  useEffect(() => {
    const reset = (nextStatus: PreviewStatus, message: string | null) => {
      setPreview(null);
      setStatus(nextStatus);
      setError(message);
      setMode("raw");
    };

    // Nothing to decrypt, or no key configured to decrypt it with.
    if (!connectionId || !database || !container || !isEncryptedContainer) {
      reset("idle", null);
      return;
    }
    if (!hasDecryptionProfile) {
      reset("idle", null);
      return;
    }
    if (!documentId) {
      reset("error", MISSING_ID_MESSAGE);
      return;
    }
    if (!partitionKeyValue) {
      reset("error", MISSING_PARTITION_KEY_MESSAGE);
      return;
    }

    let cancelled = false;
    reset("loading", null);

    void getDecryptedDocumentPreview({
      connection_id: connectionId,
      database,
      container,
      document_id: documentId,
      partition_key_value: partitionKeyValue,
    })
      .then((result) => {
        if (cancelled) return;
        setPreview(result);
        setStatus("ready");
        setError(null);
        // Land on the decrypted view only when something was actually decrypted.
        if (result.decrypted_paths.length > 0) setMode("decrypted");
      })
      .catch((err: unknown) => {
        if (cancelled) return;
        setPreview(null);
        setStatus("error");
        setMode("raw");
        setError(formatError(err));
      });

    return () => {
      cancelled = true;
    };
  }, [
    connectionId,
    database,
    container,
    documentId,
    partitionKeyValue,
    isEncryptedContainer,
    hasDecryptionProfile,
  ]);

  return { preview, status, error, mode, setMode };
}
