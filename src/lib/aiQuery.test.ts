import { describe, expect, it } from "vitest";
import {
  aiSettingsProblem,
  DEFAULT_AI_API_VERSION,
  draftFromSettings,
  sortAiNotes,
  tabUpdatesForAiQuery,
} from "./aiQuery";
import type { AiQueryResult, AiSettingsInfo } from "./types";

function result(overrides: Partial<AiQueryResult> = {}): AiQueryResult {
  return {
    query: "SELECT * FROM c",
    explanation: "",
    partition_key_value: null,
    notes: [],
    sampled_documents: 0,
    ...overrides,
  };
}

const saved: AiSettingsInfo = {
  provider: "azure_openai",
  endpoint: "https://res.openai.azure.com",
  deployment: "gpt-4o",
  api_version: "2024-10-21",
  api: "chat_completions",
  auth_mode: "key",
  has_api_key: true,
};

describe("tabUpdatesForAiQuery", () => {
  it("scopes the run to the partition the query is limited to", () => {
    expect(
      tabUpdatesForAiQuery(
        result({ query: "SELECT * FROM c WHERE c.t = 'a'", partition_key_value: "a" }),
      ),
    ).toEqual({
      query: "SELECT * FROM c WHERE c.t = 'a'",
      useCrossPartition: false,
      partitionKeyValue: "a",
    });
  });

  it("runs cross-partition and clears a stale partition value otherwise", () => {
    expect(tabUpdatesForAiQuery(result())).toEqual({
      query: "SELECT * FROM c",
      useCrossPartition: true,
      partitionKeyValue: "",
    });
  });
});

describe("sortAiNotes", () => {
  it("puts warnings first and keeps the input untouched", () => {
    const notes = [
      { severity: "good" as const, code: "a", message: "" },
      { severity: "info" as const, code: "b", message: "" },
      { severity: "warning" as const, code: "c", message: "" },
    ];
    expect(sortAiNotes(notes).map((n) => n.code)).toEqual(["c", "b", "a"]);
    expect(notes[0].code).toBe("a");
  });
});

describe("AI settings draft", () => {
  it("starts empty with the default API version", () => {
    expect(draftFromSettings(null)).toEqual({
      endpoint: "",
      deployment: "",
      apiVersion: DEFAULT_AI_API_VERSION,
      api: "chat_completions",
      authMode: "key",
      apiKey: "",
    });
  });

  it("never carries a key over from saved settings", () => {
    expect(draftFromSettings(saved).apiKey).toBe("");
  });

  it("explains what is missing", () => {
    const draft = draftFromSettings(null);
    expect(aiSettingsProblem(draft, null)).toMatch(/endpoint/);
    expect(aiSettingsProblem({ ...draft, endpoint: "http://x" }, null)).toMatch(/https/);
    expect(aiSettingsProblem({ ...draft, endpoint: "https://x" }, null)).toMatch(/deployment/);
    expect(aiSettingsProblem({ ...draft, endpoint: "https://x", deployment: "d" }, null)).toMatch(
      /API key/,
    );
    expect(
      aiSettingsProblem({ ...draft, endpoint: "https://x", deployment: "d", apiKey: "k" }, null),
    ).toBeNull();
    expect(
      aiSettingsProblem(
        { ...draft, endpoint: "https://x", deployment: "d", authMode: "entra_id" },
        null,
      ),
    ).toBeNull();
  });

  it("lets a saved key stand in for the same endpoint only", () => {
    const draft = draftFromSettings(saved);
    expect(aiSettingsProblem(draft, saved)).toBeNull();
    expect(aiSettingsProblem({ ...draft, endpoint: `${saved.endpoint}/` }, saved)).toBeNull();
    expect(
      aiSettingsProblem({ ...draft, endpoint: `${saved.endpoint}/openai/v1/` }, saved),
    ).toBeNull();
    expect(
      aiSettingsProblem({ ...draft, endpoint: "HTTPS://RES.openai.azure.com" }, saved),
    ).toBeNull();
    expect(
      aiSettingsProblem({ ...draft, endpoint: "https://other.openai.azure.com" }, saved),
    ).toMatch(/API key/);
  });
});
