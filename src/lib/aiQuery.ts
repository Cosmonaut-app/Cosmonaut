import type {
  AiNoteSeverity,
  AiQueryNote,
  AiQueryResult,
  AiSettingsInfo,
  AuthMode,
  AzureOpenAiApi,
  QueryTab,
} from "./types";

/** The Azure OpenAI API version the backend falls back to. */
export const DEFAULT_AI_API_VERSION = "2024-10-21";

/** Mirrors the backend limit, so the counter warns before the request fails. */
export const MAX_AI_PROMPT_CHARS = 2000;

/**
 * What applying a generated query changes on the tab.
 *
 * A query limited to one partition key value runs scoped to that partition,
 * which is the cheapest way to execute it; anything else runs cross-partition
 * so a stale partition value from an earlier query cannot hide its results.
 */
export function tabUpdatesForAiQuery(result: AiQueryResult): Partial<QueryTab> {
  if (result.partition_key_value) {
    return {
      query: result.query,
      useCrossPartition: false,
      partitionKeyValue: result.partition_key_value,
    };
  }
  return { query: result.query, useCrossPartition: true, partitionKeyValue: "" };
}

const SEVERITY_ORDER: Record<AiNoteSeverity, number> = { warning: 0, info: 1, good: 2 };

/** Warnings first: they are the notes that change whether to run the query. */
export function sortAiNotes(notes: AiQueryNote[]): AiQueryNote[] {
  return [...notes].sort((a, b) => SEVERITY_ORDER[a.severity] - SEVERITY_ORDER[b.severity]);
}

export interface AiSettingsDraft {
  endpoint: string;
  deployment: string;
  apiVersion: string;
  api: AzureOpenAiApi;
  authMode: AuthMode;
  apiKey: string;
}

export function draftFromSettings(settings: AiSettingsInfo | null): AiSettingsDraft {
  return {
    endpoint: settings?.endpoint ?? "",
    deployment: settings?.deployment ?? "",
    apiVersion: settings?.api_version ?? DEFAULT_AI_API_VERSION,
    api: settings?.api ?? "chat_completions",
    authMode: settings?.auth_mode ?? "key",
    apiKey: "",
  };
}

/**
 * The first thing stopping the draft from being saved, or null.
 *
 * The backend validates the same rules; checking here keeps Save disabled
 * with a reason instead of failing on click.
 */
export function aiSettingsProblem(
  draft: AiSettingsDraft,
  saved: AiSettingsInfo | null,
): string | null {
  const endpoint = draft.endpoint.trim();
  if (!endpoint) return "Enter the Azure OpenAI endpoint.";
  if (!/^https:\/\//i.test(endpoint)) return "The endpoint must start with https://.";
  if (!draft.deployment.trim()) return "Enter the deployment name.";
  if (draft.authMode === "key" && !draft.apiKey.trim()) {
    const keepsSavedKey =
      saved?.has_api_key && saved.auth_mode === "key" && sameEndpoint(saved.endpoint, endpoint);
    if (!keepsSavedKey) return "Enter an API key, or switch to Entra ID.";
  }
  return null;
}

function sameEndpoint(a: string, b: string): boolean {
  return endpointOrigin(a) === endpointOrigin(b);
}

/** The backend keeps only the URL's origin, so that is what is compared. */
function endpointOrigin(value: string): string {
  try {
    return new URL(value.trim()).origin.toLowerCase();
  } catch {
    return value.trim().toLowerCase();
  }
}
