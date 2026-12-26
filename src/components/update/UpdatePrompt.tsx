import { useEffect } from "react";
import { toast } from "sonner";
import { type AvailableUpdate, checkForUpdate, describeUpdateReady } from "@/lib/updates";

/**
 * Offers an in-app update when a newer release is out.
 *
 * Checks once on startup, in the background: if there is an update, it surfaces
 * a persistent toast with a single "Update & restart" action. Nothing is
 * downloaded until the user asks, and a failed or dev-mode check is silent — an
 * update is a courtesy, never an interruption. Mounted once near the app root;
 * renders nothing.
 */
export function UpdatePrompt() {
  useEffect(() => {
    let cancelled = false;

    void checkForUpdate().then((update) => {
      if (cancelled || !update) return;
      offerUpdate(update);
    });

    return () => {
      cancelled = true;
    };
  }, []);

  return null;
}

function offerUpdate(update: AvailableUpdate): void {
  toast("A new version of Cosmonaut is available", {
    description: describeUpdateReady(update.version),
    duration: Number.POSITIVE_INFINITY,
    action: {
      label: "Update & restart",
      onClick: () => {
        const progress = toast.loading("Downloading update…");
        void update.apply().catch(() => {
          toast.error("Update failed", {
            id: progress,
            description: "Please try again later or download the latest version manually.",
          });
        });
      },
    },
  });
}
