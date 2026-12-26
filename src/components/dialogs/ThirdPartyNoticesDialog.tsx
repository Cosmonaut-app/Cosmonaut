import { useEffect, useState } from "react";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";

const NOTICES_URL = "/third-party-notices.txt";
const HEADING = "THIRD-PARTY NOTICES";

interface ThirdPartyNoticesDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/** The licenses of the software Cosmonaut ships, written by `scripts/third-party-notices.mjs`. */
export function ThirdPartyNoticesDialog({ open, onOpenChange }: ThirdPartyNoticesDialogProps) {
  const [notices, setNotices] = useState<string | null>(null);
  const [isMissing, setIsMissing] = useState(false);

  useEffect(() => {
    if (!open || notices !== null) return;
    let isCurrent = true;
    fetch(NOTICES_URL)
      .then((response) => response.text())
      .then((text) => {
        // A missing file is answered with the app's own HTML, not with a 404.
        if (!text.startsWith(HEADING)) throw new Error("not generated");
        if (isCurrent) setNotices(text);
      })
      .catch(() => {
        if (isCurrent) setIsMissing(true);
      });
    return () => {
      isCurrent = false;
    };
  }, [open, notices]);

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-3xl">
        <DialogHeader>
          <DialogTitle>Licenses</DialogTitle>
          <DialogDescription>
            Cosmonaut is open source under the Apache License 2.0. It includes the software below.
          </DialogDescription>
        </DialogHeader>
        {isMissing ? (
          <p className="text-sm text-muted-foreground">
            The notices are generated when the app is packaged, so this development build has none.
          </p>
        ) : (
          <pre className="max-h-[60vh] select-text overflow-auto whitespace-pre-wrap break-words rounded-md bg-muted/40 p-3 font-mono text-[11px]">
            {notices ?? "Loading…"}
          </pre>
        )}
      </DialogContent>
    </Dialog>
  );
}
