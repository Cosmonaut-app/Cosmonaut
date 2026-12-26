import {
  AlertTriangle,
  ArrowUp,
  CheckCircle2,
  Info,
  Loader2,
  Play,
  Settings2,
  Sparkles,
  TextCursorInput,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { AiSettingsForm } from "@/components/editor/AiSettingsForm";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { MAX_AI_PROMPT_CHARS, sortAiNotes, tabUpdatesForAiQuery } from "@/lib/aiQuery";
import * as commands from "@/lib/commands";
import type { AiNoteSeverity, AiQueryResult, AiSettingsInfo, QueryTab } from "@/lib/types";

type AiQueryPopoverProps = {
  tab: QueryTab;
  onApply: (updates: Partial<QueryTab>) => void;
  onApplyAndRun: (updates: Partial<QueryTab>) => void;
};

const NOTE_STYLE: Record<AiNoteSeverity, string> = {
  warning: "text-amber-700 dark:text-amber-300",
  info: "text-muted-foreground",
  good: "text-emerald-600 dark:text-emerald-400",
};

/** Starting points for an empty composer; they only fill it, never send. */
const SUGGESTIONS = [
  "The 50 most recently changed documents",
  "Count documents grouped by type",
  "Documents missing an email field",
];

function NoteIcon({ severity }: { severity: AiNoteSeverity }) {
  const className = `mt-0.5 h-3.5 w-3.5 shrink-0 ${NOTE_STYLE[severity]}`;
  if (severity === "warning") return <AlertTriangle className={className} />;
  if (severity === "good") return <CheckCircle2 className={className} />;
  return <Info className={className} />;
}

/** The assistant's mark, used in the header and beside each of its replies. */
function AssistantAvatar({ size = "sm" }: { size?: "sm" | "md" }) {
  const box = size === "md" ? "size-7" : "size-5";
  const icon = size === "md" ? "size-3.5" : "size-3";
  return (
    <span
      aria-hidden
      className={`${box} grid shrink-0 place-items-center rounded-full bg-cosmic-gradient text-white dark:text-neutral-900`}
    >
      <Sparkles className={icon} />
    </span>
  );
}

/**
 * Describe the data, get a query.
 *
 * The backend reads the container's partition key, indexing policy and a few
 * documents' field names, asks the configured model, and reviews the answer
 * for RU cost before it is shown here.
 */
export function AiQueryPopover({ tab, onApply, onApplyAndRun }: AiQueryPopoverProps) {
  const [open, setOpen] = useState(false);
  // undefined: not loaded yet; null: nothing configured.
  const [settings, setSettings] = useState<AiSettingsInfo | null | undefined>(undefined);
  const [editingSettings, setEditingSettings] = useState(false);
  const [prompt, setPrompt] = useState("");
  // The request the reply on screen answers; the composer is free for the next one.
  const [asked, setAsked] = useState<string | null>(null);
  const [result, setResult] = useState<AiQueryResult | null>(null);
  const composerRef = useRef<HTMLTextAreaElement>(null);

  const loadSettings = useAsyncAction(
    async () => {
      const loaded = await commands.getAiSettings();
      setSettings(loaded);
      return loaded;
    },
    { errorMessage: "Failed to load AI settings" },
  );

  const generate = useAsyncAction(
    (request: string) =>
      commands.generateAiQuery({
        connection_id: tab.connectionId,
        database: tab.database,
        container: tab.container,
        prompt: request,
        current_query: tab.query.trim() || null,
      }),
    { errorMessage: "AI Query failed" },
  );

  // Settings are read when the popover opens rather than on mount, so the
  // toolbar does not call the backend for a feature that may never be used.
  // Every opening rereads them: the toolbar's settings dialog may have
  // changed them in the meantime.
  // biome-ignore lint/correctness/useExhaustiveDependencies: load once per opening, not on every state change, so a failure is not retried in a loop
  useEffect(() => {
    if (open) void loadSettings.run();
  }, [open]);

  // A query written for one container is wrong for any other.
  // biome-ignore lint/correctness/useExhaustiveDependencies: reset is keyed on the container identity only
  useEffect(() => {
    setResult(null);
    setAsked(null);
  }, [tab.connectionId, tab.database, tab.container]);

  const tooLong = prompt.length > MAX_AI_PROMPT_CHARS;
  const canGenerate = prompt.trim().length > 0 && !tooLong && !generate.isPending;

  const handleGenerate = async () => {
    if (!canGenerate) return;
    const request = prompt.trim();
    setResult(null);
    setAsked(request);
    const generated = await generate.run(request);
    if (generated) {
      setResult(generated);
      setPrompt("");
    } else {
      // Nothing answered it: leave the request in the composer to retry or edit.
      setAsked(null);
    }
  };

  const apply = (run: boolean) => {
    if (!result) return;
    const updates = tabUpdatesForAiQuery(result);
    setOpen(false);
    if (run) onApplyAndRun(updates);
    else onApply(updates);
  };

  const fillSuggestion = (text: string) => {
    setPrompt(text);
    composerRef.current?.focus();
  };

  const showSettings = settings === null || editingSettings;
  const conversationStarted = asked !== null;

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button size="sm" variant="ghost" className="group h-7 gap-1.5 text-xs">
          <Sparkles className="h-3.5 w-3.5 text-cosmic-violet transition-transform group-hover:rotate-12" />
          <span className="hidden sm:inline">AI Query</span>
        </Button>
      </PopoverTrigger>
      <PopoverContent className="relative w-[30rem] overflow-hidden p-0" align="start">
        {/* The assistant's edge: one gradient hairline, the only decoration on the panel. */}
        <div aria-hidden className="h-px w-full bg-cosmic-gradient opacity-80" />

        {settings === undefined ? (
          loadSettings.isPending || !loadSettings.error ? (
            <div className="flex items-center gap-2 p-4 text-xs text-muted-foreground">
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
              Loading AI settings…
            </div>
          ) : (
            <div className="flex items-center justify-between gap-2 p-4 text-xs text-destructive">
              <span>{loadSettings.error}</span>
              <Button size="sm" variant="bezel" onClick={() => void loadSettings.run()}>
                Retry
              </Button>
            </div>
          )
        ) : showSettings ? (
          <div className="p-3">
            <AiSettingsForm
              settings={settings}
              onSaved={(saved) => {
                setSettings(saved);
                setEditingSettings(false);
              }}
              onRemoved={() => {
                setSettings(null);
                setEditingSettings(false);
                setResult(null);
                setAsked(null);
              }}
              onCancel={settings ? () => setEditingSettings(false) : undefined}
            />
          </div>
        ) : (
          <div className="flex flex-col">
            <div className="flex items-center gap-2.5 px-3 pt-3 pb-2">
              <AssistantAvatar size="md" />
              <div className="min-w-0 flex-1">
                <div className="text-sm font-semibold">AI Query</div>
                <p className="truncate text-[11px] text-muted-foreground">
                  Writes queries for{" "}
                  <span className="font-mono">
                    {tab.database}/{tab.container}
                  </span>
                  , using its partition key and indexes
                </p>
              </div>
              <Button
                size="icon-sm"
                variant="ghost"
                title="AI settings"
                aria-label="AI settings"
                onClick={() => setEditingSettings(true)}
              >
                <Settings2 className="h-3.5 w-3.5" />
              </Button>
            </div>

            <div className="max-h-[min(26rem,55vh)] space-y-3 overflow-y-auto px-3 pb-3">
              {!conversationStarted && (
                <div className="space-y-2 pt-1">
                  <p className="text-xs text-muted-foreground">
                    Describe the documents you want in plain words. Try one of these:
                  </p>
                  <div className="flex flex-wrap gap-1.5">
                    {SUGGESTIONS.map((text) => (
                      <button
                        key={text}
                        type="button"
                        onClick={() => fillSuggestion(text)}
                        className="rounded-full border border-border bg-card px-2.5 py-1 text-[11px] text-foreground/80 outline-none transition-colors hover:border-primary/50 hover:bg-accent hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/60"
                      >
                        {text}
                      </button>
                    ))}
                  </div>
                </div>
              )}

              {asked !== null && (
                <div className="flex justify-end">
                  <p className="max-w-[85%] whitespace-pre-wrap break-words rounded-2xl rounded-br-md bg-primary px-3 py-1.5 text-xs text-primary-foreground">
                    {asked}
                  </p>
                </div>
              )}

              {generate.isPending && (
                <div className="flex items-center gap-2" role="status">
                  <AssistantAvatar />
                  <span className="ai-thinking text-xs font-medium">
                    Reading the container and writing a query
                  </span>
                  <span aria-hidden className="ai-dots flex gap-0.5">
                    <span />
                    <span />
                    <span />
                  </span>
                </div>
              )}

              {result && (
                <div className="ai-reply flex gap-2">
                  <AssistantAvatar />
                  <div className="min-w-0 flex-1 space-y-2">
                    {result.explanation && (
                      <p className="text-xs leading-relaxed">{result.explanation}</p>
                    )}
                    <div className="overflow-hidden rounded-lg border border-border bg-muted/40">
                      <div className="flex items-center justify-between border-b border-border/60 px-2 py-1 text-[10px] text-muted-foreground">
                        <span>Cosmos DB SQL</span>
                        <span>
                          From {result.sampled_documents} sampled{" "}
                          {result.sampled_documents === 1 ? "document" : "documents"}
                        </span>
                      </div>
                      <pre
                        data-testid="ai-query-result"
                        className="max-h-40 select-text overflow-auto whitespace-pre-wrap break-words p-2 font-mono text-xs"
                      >
                        {result.query}
                      </pre>
                    </div>
                    {result.notes.length > 0 && (
                      <ul className="space-y-1">
                        {sortAiNotes(result.notes).map((note) => (
                          <li
                            key={note.code}
                            className={`flex gap-1.5 text-xs ${NOTE_STYLE[note.severity]}`}
                          >
                            <NoteIcon severity={note.severity} />
                            <span>{note.message}</span>
                          </li>
                        ))}
                      </ul>
                    )}
                    <div className="flex gap-2 pt-0.5">
                      <Button size="sm" variant="bezel" onClick={() => apply(false)}>
                        <TextCursorInput className="h-3.5 w-3.5" />
                        Use query
                      </Button>
                      <Button size="sm" variant="default" onClick={() => apply(true)}>
                        <Play className="h-3.5 w-3.5 fill-current" />
                        Use and run
                      </Button>
                    </div>
                  </div>
                </div>
              )}
            </div>

            <div className="border-t border-border/60 bg-muted/30 p-2.5">
              <div className="rounded-xl bg-border p-px transition-colors focus-within:bg-cosmic-gradient">
                <div className="flex items-end gap-1.5 rounded-[11px] bg-card p-1.5 dark:bg-popover">
                  <textarea
                    ref={composerRef}
                    aria-label="Describe the query"
                    rows={2}
                    className="max-h-32 min-h-10 flex-1 resize-none bg-transparent px-1.5 py-1 text-[13px] outline-none placeholder:text-muted-foreground"
                    placeholder={
                      result
                        ? "Describe a different query…"
                        : "Open orders over $100 for tenant acme, newest first"
                    }
                    value={prompt}
                    onChange={(e) => setPrompt(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
                        e.preventDefault();
                        void handleGenerate();
                      }
                    }}
                  />
                  <button
                    type="button"
                    aria-label="Generate"
                    title="Generate (⌘↵)"
                    onClick={handleGenerate}
                    disabled={!canGenerate}
                    className="grid size-7 shrink-0 place-items-center rounded-full bg-cosmic-gradient text-white dark:text-neutral-900 outline-none transition-opacity focus-visible:ring-[3px] focus-visible:ring-ring/60 disabled:opacity-30"
                  >
                    {generate.isPending ? (
                      <Loader2 className="size-3.5 animate-spin" />
                    ) : (
                      <ArrowUp className="size-4" strokeWidth={2.5} />
                    )}
                  </button>
                </div>
              </div>
              <div className="mt-1.5 flex items-center justify-between gap-3 px-1 text-[10px] text-muted-foreground">
                <span>
                  Your request, the current query and field names are sent. Sampled document values
                  are not.
                </span>
                <span className={`shrink-0 tabular-nums ${tooLong ? "text-destructive" : ""}`}>
                  {prompt.length}/{MAX_AI_PROMPT_CHARS}
                </span>
              </div>
            </div>
          </div>
        )}
      </PopoverContent>
    </Popover>
  );
}
