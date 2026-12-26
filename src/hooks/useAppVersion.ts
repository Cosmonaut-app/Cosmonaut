import { getVersion } from "@tauri-apps/api/app";
import { useEffect, useState } from "react";

/**
 * Reads the app version actually bundled by Tauri at runtime.
 *
 * `getVersion()` rejects outside the Tauri runtime (e.g. `npm run dev` in a
 * plain browser) and is mocked out in tests. Rather than surface an error for
 * what is a purely cosmetic status-bar label, a rejection is treated the same
 * as "not resolved yet": the hook stays at `null` and the caller simply
 * renders nothing rather than a wrong or stale version string.
 */
export function useAppVersion(): string | null {
  const [version, setVersion] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;

    void getVersion()
      .then((result) => {
        if (cancelled) return;
        setVersion(result);
      })
      .catch(() => {
        // No runtime version available (browser dev mode, or the call is
        // mocked to reject in tests) — stay at the not-loaded state.
      });

    return () => {
      cancelled = true;
    };
  }, []);

  return version;
}
