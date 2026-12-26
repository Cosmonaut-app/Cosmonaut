import { ArrowRight, PlayCircle, Plug, Terminal } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  isOnboardingComplete,
  markOnboardingComplete,
  shouldShowOnboarding,
} from "@/lib/onboarding";
import { useConnectionStore } from "@/stores/connectionStore";
import { useExplorerStore } from "@/stores/explorerStore";

interface PathProps {
  icon: React.ReactNode;
  title: string;
  description: string;
  action: string;
  recommended?: boolean;
  busy?: boolean;
  onClick: () => void;
}

function OnboardingPath({
  icon,
  title,
  description,
  action,
  recommended,
  busy,
  onClick,
}: PathProps) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={busy}
      className="group flex w-full items-center gap-4 rounded-lg border border-border bg-card px-4 py-3 text-left transition-colors hover:border-primary/50 hover:bg-accent/40 disabled:pointer-events-none disabled:opacity-60"
    >
      <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-md bg-primary/10 text-primary">
        {icon}
      </span>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          <p className="text-sm font-semibold">{title}</p>
          {recommended && (
            <span className="rounded-full bg-primary/15 px-1.5 py-0.5 text-[10px] font-medium text-primary">
              Fastest
            </span>
          )}
        </div>
        <p className="text-xs text-muted-foreground">{description}</p>
      </div>
      <span className="shrink-0 text-xs font-medium text-muted-foreground group-hover:text-primary">
        {busy ? "Loading…" : action}
        {!busy && <ArrowRight className="ml-1 inline h-3 w-3" />}
      </span>
    </button>
  );
}

/**
 * The first-run welcome.
 *
 * Three ways to a populated app in under a minute: discover accounts through the
 * Azure CLI (no keys to paste), paste a connection by hand, or explore built-in
 * sample data with no Azure account at all — so a curious first launch never
 * dead-ends on an empty screen.
 */
export function Onboarding() {
  const connections = useConnectionStore((state) => state.connections);
  const hasLoaded = useConnectionStore((state) => state.hasLoaded);
  const setShowManager = useConnectionStore((state) => state.setShowManager);
  const addSampleConnection = useConnectionStore((state) => state.addSampleConnection);
  const loadDatabases = useExplorerStore((state) => state.loadDatabases);

  const [completed, setCompleted] = useState(isOnboardingComplete);
  const [addingSample, setAddingSample] = useState(false);

  const open = shouldShowOnboarding({
    hasLoaded,
    connectionCount: connections.length,
    completed,
  });

  const finish = () => {
    markOnboardingComplete();
    setCompleted(true);
  };

  const openConnectionManager = () => {
    finish();
    setShowManager(true);
  };

  const exploreSample = async () => {
    setAddingSample(true);
    try {
      const id = await addSampleConnection();
      await loadDatabases(id).catch(() => {
        // The switcher still shows the connection; the tree can be expanded by hand.
      });
      finish();
      toast.success("Sample data ready", {
        description: "Explore a populated workspace — it is read-only.",
      });
    } catch {
      toast.error("Could not load the sample data");
    } finally {
      setAddingSample(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={(next) => !next && finish()}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>Welcome to Cosmonaut</DialogTitle>
          <DialogDescription>
            A fast, native Cosmos DB explorer. Pick a way in — you can add more connections any
            time.
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-2.5">
          <OnboardingPath
            icon={<Terminal className="h-4 w-4" />}
            title="Connect with Azure CLI"
            description="Discover accounts your az login can reach — no keys to paste."
            action="Connect"
            recommended
            onClick={openConnectionManager}
          />
          <OnboardingPath
            icon={<Plug className="h-4 w-4" />}
            title="Add a connection manually"
            description="Paste an endpoint and account key, or use Entra ID."
            action="Add"
            onClick={openConnectionManager}
          />
          <OnboardingPath
            icon={<PlayCircle className="h-4 w-4" />}
            title="Explore sample data"
            description="A populated, read-only workspace. No Azure account needed."
            action="Explore"
            busy={addingSample}
            onClick={exploreSample}
          />
        </div>

        <div className="flex justify-end">
          <Button variant="ghost" size="sm" onClick={finish}>
            Skip for now
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
