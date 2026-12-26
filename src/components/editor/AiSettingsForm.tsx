import { Loader2 } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { aiSettingsProblem, DEFAULT_AI_API_VERSION, draftFromSettings } from "@/lib/aiQuery";
import * as commands from "@/lib/commands";
import type { AiSettingsInfo, AuthMode, AzureOpenAiApi } from "@/lib/types";

type AiSettingsFormProps = {
  settings: AiSettingsInfo | null;
  onSaved: (settings: AiSettingsInfo) => void;
  onRemoved: () => void;
  /** Shown when there are saved settings to go back to. */
  onCancel?: () => void;
};

/**
 * Where AI Query sends requests. Azure OpenAI is the only provider so far,
 * so the form is its fields; the key is write-only and never read back.
 */
export function AiSettingsForm({ settings, onSaved, onRemoved, onCancel }: AiSettingsFormProps) {
  const [draft, setDraft] = useState(() => draftFromSettings(settings));
  const problem = aiSettingsProblem(draft, settings);

  const save = useAsyncAction(
    () =>
      commands.saveAiSettings({
        provider: "azure_openai",
        endpoint: draft.endpoint.trim(),
        deployment: draft.deployment.trim(),
        api_version: draft.apiVersion.trim() || null,
        api: draft.api,
        auth_mode: draft.authMode,
        api_key: draft.authMode === "key" ? draft.apiKey.trim() || null : null,
      }),
    { errorMessage: "Failed to save AI settings", successMessage: "AI settings saved" },
  );

  const remove = useAsyncAction(() => commands.deleteAiSettings(), {
    errorMessage: "Failed to remove AI settings",
    successMessage: "AI settings removed",
    rethrow: true,
  });

  const handleSave = async () => {
    const saved = await save.run();
    if (saved) onSaved(saved);
  };

  const handleRemove = async () => {
    try {
      await remove.run();
      onRemoved();
    } catch {
      // Already reported by the toast; the settings stay as they were.
    }
  };

  const keyPlaceholder =
    settings?.has_api_key && settings.auth_mode === "key" ? "Saved. Leave blank to keep it" : "";

  return (
    <form
      className="space-y-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (!problem) void handleSave();
      }}
    >
      <div>
        <div className="text-sm font-medium">Azure OpenAI</div>
        <p className="text-xs text-muted-foreground">
          Queries are written by a deployment in your own Azure OpenAI resource.
        </p>
      </div>

      <div className="space-y-1.5">
        <Label htmlFor="ai-endpoint" className="text-xs">
          Endpoint
        </Label>
        <Input
          id="ai-endpoint"
          className="font-mono text-xs"
          placeholder="https://my-resource.openai.azure.com"
          value={draft.endpoint}
          onChange={(e) => setDraft({ ...draft, endpoint: e.target.value })}
        />
      </div>

      <div className="flex gap-2">
        <div className="flex-1 space-y-1.5">
          <Label htmlFor="ai-deployment" className="text-xs">
            Deployment
          </Label>
          <Input
            id="ai-deployment"
            className="font-mono text-xs"
            placeholder="gpt-4o"
            value={draft.deployment}
            onChange={(e) => setDraft({ ...draft, deployment: e.target.value })}
          />
        </div>
      </div>

      <div className="space-y-1.5">
        <Label className="text-xs">API</Label>
        <Select
          value={draft.api}
          onValueChange={(value) => setDraft({ ...draft, api: value as AzureOpenAiApi })}
        >
          <SelectTrigger className="h-8 text-xs" aria-label="API">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="chat_completions">Chat Completions</SelectItem>
            <SelectItem value="responses">Responses (v1)</SelectItem>
          </SelectContent>
        </Select>
      </div>

      {draft.api === "chat_completions" ? (
        <div className="space-y-1.5">
          <Label htmlFor="ai-api-version" className="text-xs">
            API version
          </Label>
          <Input
            id="ai-api-version"
            className="font-mono text-xs"
            placeholder={DEFAULT_AI_API_VERSION}
            value={draft.apiVersion}
            onChange={(e) => setDraft({ ...draft, apiVersion: e.target.value })}
          />
          <p className="text-[11px] text-muted-foreground">
            The Azure OpenAI REST API version, not the model's version. Leave it blank for{" "}
            {DEFAULT_AI_API_VERSION}.
          </p>
        </div>
      ) : (
        <p className="text-[11px] text-muted-foreground">
          Uses the versionless <span className="font-mono">/openai/v1/responses</span> route. Some
          newer models are only served there.
        </p>
      )}

      <div className="space-y-1.5">
        <Label className="text-xs">Authentication</Label>
        <Select
          value={draft.authMode}
          onValueChange={(value) => setDraft({ ...draft, authMode: value as AuthMode })}
        >
          <SelectTrigger className="h-8 text-xs" aria-label="Authentication">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="key">API key</SelectItem>
            <SelectItem value="entra_id">Entra ID (Azure CLI login)</SelectItem>
          </SelectContent>
        </Select>
      </div>

      {draft.authMode === "key" ? (
        <div className="space-y-1.5">
          <Label htmlFor="ai-api-key" className="text-xs">
            API key
          </Label>
          <Input
            id="ai-api-key"
            type="password"
            autoComplete="off"
            className="font-mono text-xs"
            placeholder={keyPlaceholder}
            value={draft.apiKey}
            onChange={(e) => setDraft({ ...draft, apiKey: e.target.value })}
          />
        </div>
      ) : (
        <p className="text-xs text-muted-foreground">
          Uses your <span className="font-mono">az login</span>. The account needs the Cognitive
          Services OpenAI User role on the resource.
        </p>
      )}

      {problem && <p className="text-xs text-muted-foreground">{problem}</p>}

      <div className="flex items-center gap-2">
        <Button type="submit" size="sm" disabled={!!problem || save.isPending}>
          {save.isPending && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
          Save
        </Button>
        {onCancel && (
          <Button type="button" size="sm" variant="ghost" onClick={onCancel}>
            Cancel
          </Button>
        )}
        {settings && (
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className="ml-auto text-destructive"
            onClick={handleRemove}
            disabled={remove.isPending}
          >
            Remove
          </Button>
        )}
      </div>
    </form>
  );
}
