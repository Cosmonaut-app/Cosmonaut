import { Copy, Download, RefreshCw, Upload } from "lucide-react";
import { Button } from "@/components/ui/button";

export type ContainerAction = "export" | "import" | "recreate" | "duplicate";

type ActionChoice = {
  action: ContainerAction;
  title: string;
  description: string;
  icon: React.ReactNode;
};

const ACTIONS: ActionChoice[] = [
  {
    action: "export",
    title: "Export Container",
    description: "Download all documents as JSON file",
    icon: <Download className="h-5 w-5 text-cosmic-cyan" />,
  },
  {
    action: "import",
    title: "Import Documents",
    description: "Upload documents from JSON file",
    icon: <Upload className="h-5 w-5 text-cosmic-success" />,
  },
  {
    action: "duplicate",
    title: "Duplicate Container",
    description: "Create a new container with same settings",
    icon: <Copy className="h-5 w-5 text-blue-500" />,
  },
  {
    action: "recreate",
    title: "Recreate Container",
    description: "Delete and recreate with same settings",
    icon: <RefreshCw className="h-5 w-5 text-orange-500" />,
  },
];

/**
 * The landing screen of the container actions dialog.
 *
 * Purely presentational and driven by a data table, so adding an action is one
 * entry rather than another 18-line copy of the same button markup.
 */
export function ContainerActionMenu({ onSelect }: { onSelect: (action: ContainerAction) => void }) {
  return (
    <div className="grid gap-3 py-4">
      {ACTIONS.map((choice) => (
        <ActionButton key={choice.action} choice={choice} onSelect={onSelect} />
      ))}
    </div>
  );
}

function ActionButton({
  choice,
  onSelect,
}: {
  choice: ActionChoice;
  onSelect: (action: ContainerAction) => void;
}) {
  const { action, title, description, icon } = choice;

  return (
    <Button
      variant="bezel"
      className="justify-start gap-3 h-auto py-3"
      onClick={() => onSelect(action)}
    >
      {icon}
      <div className="text-left">
        <div className="font-medium">{title}</div>
        <div className="text-xs text-muted-foreground">{description}</div>
      </div>
    </Button>
  );
}
