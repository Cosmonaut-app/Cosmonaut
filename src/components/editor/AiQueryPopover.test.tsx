import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AiQueryResult, AiSettingsInfo, QueryTab } from "@/lib/types";
import { failCommand, invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { AiQueryPopover } from "./AiQueryPopover";

const toastError = vi.fn();
vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: (...args: unknown[]) => toastError(...args) },
}));

const settings: AiSettingsInfo = {
  provider: "azure_openai",
  endpoint: "https://res.openai.azure.com",
  deployment: "gpt-4o",
  api_version: "2024-10-21",
  api: "chat_completions",
  auth_mode: "entra_id",
  has_api_key: false,
};

const generated: AiQueryResult = {
  query: "SELECT c.id FROM c WHERE c.tenantId = 'acme'",
  explanation: "Ids of acme's documents.",
  partition_key_value: "acme",
  notes: [
    { severity: "good", code: "single_partition", message: "Runs inside one logical partition." },
    { severity: "warning", code: "unindexed_filter", message: "c.payload is excluded." },
  ],
  sampled_documents: 20,
};

const tab = {
  id: "tab-1",
  connectionId: "conn-1",
  database: "shop",
  container: "orders",
  query: "SELECT * FROM c",
} as QueryTab;

function renderPopover() {
  const onApply = vi.fn();
  const onApplyAndRun = vi.fn();
  render(<AiQueryPopover tab={tab} onApply={onApply} onApplyAndRun={onApplyAndRun} />);
  return { onApply, onApplyAndRun };
}

const openPopover = () => userEvent.click(screen.getByRole("button", { name: /AI Query/ }));

beforeEach(() => {
  resetInvoke();
  toastError.mockClear();
});

describe("AiQueryPopover", () => {
  it("does not touch the backend until opened", () => {
    routeInvoke({ get_ai_settings: settings });
    renderPopover();
    expect(invocationsOf("get_ai_settings")).toHaveLength(0);
  });

  it("rereads settings each time it opens", async () => {
    routeInvoke({ get_ai_settings: null });
    renderPopover();
    await openPopover();
    expect(await screen.findByLabelText("Endpoint")).toBeInTheDocument();

    // Configured elsewhere (the toolbar's settings dialog) while closed.
    await userEvent.keyboard("{Escape}");
    routeInvoke({ get_ai_settings: settings });
    await openPopover();

    expect(await screen.findByLabelText("Describe the query")).toBeInTheDocument();
    expect(invocationsOf("get_ai_settings")).toHaveLength(2);
  });

  it("asks for settings when none are saved", async () => {
    routeInvoke({ get_ai_settings: null });
    renderPopover();
    await openPopover();

    expect(await screen.findByLabelText("Endpoint")).toBeInTheDocument();
    expect(screen.queryByLabelText("Describe the query")).toBeNull();
  });

  it("generates a query for the tab's container and applies it", async () => {
    routeInvoke({ get_ai_settings: settings, generate_ai_query: generated });
    const { onApply, onApplyAndRun } = renderPopover();
    await openPopover();

    await userEvent.type(await screen.findByLabelText("Describe the query"), "ids for acme");
    await userEvent.click(screen.getByRole("button", { name: "Generate" }));

    expect(await screen.findByTestId("ai-query-result")).toHaveTextContent(generated.query);
    expect(invocationsOf("generate_ai_query")).toEqual([
      {
        request: {
          connection_id: "conn-1",
          database: "shop",
          container: "orders",
          prompt: "ids for acme",
          current_query: "SELECT * FROM c",
        },
      },
    ]);
    expect(screen.getByText(generated.explanation)).toBeInTheDocument();
    const notes = screen.getAllByRole("listitem").map((item) => item.textContent);
    expect(notes).toEqual(["c.payload is excluded.", "Runs inside one logical partition."]);

    await userEvent.click(screen.getByRole("button", { name: "Use query" }));
    expect(onApply).toHaveBeenCalledWith({
      query: generated.query,
      useCrossPartition: false,
      partitionKeyValue: "acme",
    });
    expect(onApplyAndRun).not.toHaveBeenCalled();
  });

  it("can apply and run in one step", async () => {
    routeInvoke({ get_ai_settings: settings, generate_ai_query: generated });
    const { onApply, onApplyAndRun } = renderPopover();
    await openPopover();

    await userEvent.type(await screen.findByLabelText("Describe the query"), "ids{Meta>}{Enter}");
    await userEvent.click(await screen.findByRole("button", { name: "Use and run" }));

    expect(onApplyAndRun).toHaveBeenCalledTimes(1);
    expect(onApply).not.toHaveBeenCalled();
  });

  it("fills the composer from a suggestion without sending it", async () => {
    routeInvoke({ get_ai_settings: settings });
    renderPopover();
    await openPopover();

    await userEvent.click(
      await screen.findByRole("button", { name: "Count documents grouped by type" }),
    );

    expect(screen.getByLabelText("Describe the query")).toHaveValue(
      "Count documents grouped by type",
    );
    expect(invocationsOf("generate_ai_query")).toHaveLength(0);
  });

  it("shows the request as asked and clears the composer for the next one", async () => {
    routeInvoke({ get_ai_settings: settings, generate_ai_query: generated });
    renderPopover();
    await openPopover();

    await userEvent.type(await screen.findByLabelText("Describe the query"), "ids for acme");
    await userEvent.click(screen.getByRole("button", { name: "Generate" }));

    await screen.findByTestId("ai-query-result");
    expect(screen.getByText("ids for acme")).toBeInTheDocument();
    expect(screen.getByLabelText("Describe the query")).toHaveValue("");
  });

  it("will not send an empty or oversized request", async () => {
    routeInvoke({ get_ai_settings: settings });
    renderPopover();
    await openPopover();

    const generate = await screen.findByRole("button", { name: "Generate" });
    expect(generate).toBeDisabled();

    const input = screen.getByLabelText("Describe the query");
    await userEvent.click(input);
    await userEvent.paste("x".repeat(2001));
    expect(generate).toBeDisabled();
    expect(screen.getByText("2001/2000")).toBeInTheDocument();
  });

  it("reports a failed generation", async () => {
    routeInvoke({ get_ai_settings: settings });
    failCommand("generate_ai_query", "Azure OpenAI returned 401");
    renderPopover();
    await openPopover();

    await userEvent.type(await screen.findByLabelText("Describe the query"), "x");
    await userEvent.click(screen.getByRole("button", { name: "Generate" }));

    await waitFor(() =>
      expect(toastError).toHaveBeenCalledWith("AI Query failed: Azure OpenAI returned 401"),
    );
    expect(screen.queryByTestId("ai-query-result")).toBeNull();
    // The request stays put so it can be retried or edited.
    expect(screen.getByLabelText("Describe the query")).toHaveValue("x");
  });

  it("opens the settings form from the gear", async () => {
    routeInvoke({ get_ai_settings: settings });
    renderPopover();
    await openPopover();

    await userEvent.click(await screen.findByRole("button", { name: "AI settings" }));
    expect(screen.getByLabelText("Endpoint")).toHaveValue(settings.endpoint);

    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.getByLabelText("Describe the query")).toBeInTheDocument();
  });

  it("offers a retry when settings fail to load", async () => {
    routeInvoke({});
    failCommand("get_ai_settings", "store locked");
    renderPopover();
    await openPopover();

    expect(await screen.findByText(/store locked/)).toBeInTheDocument();
    routeInvoke({ get_ai_settings: settings });
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByLabelText("Describe the query")).toBeInTheDocument();
  });
});
