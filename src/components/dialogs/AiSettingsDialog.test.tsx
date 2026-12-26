import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AiSettingsInfo } from "@/lib/types";
import { failCommand, invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { AiSettingsDialog } from "./AiSettingsDialog";

vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const saved: AiSettingsInfo = {
  provider: "azure_openai",
  endpoint: "https://res.openai.azure.com",
  deployment: "gpt-4o",
  api_version: "2024-10-21",
  api: "chat_completions",
  auth_mode: "key",
  has_api_key: true,
};

beforeEach(() => {
  resetInvoke();
});

describe("AiSettingsDialog", () => {
  it("loads nothing while closed", () => {
    routeInvoke({ get_ai_settings: saved });
    render(<AiSettingsDialog open={false} onOpenChange={vi.fn()} />);
    expect(invocationsOf("get_ai_settings")).toHaveLength(0);
  });

  it("edits the saved settings and closes on save", async () => {
    routeInvoke({
      get_ai_settings: saved,
      save_ai_settings: { ...saved, deployment: "gpt-5" },
    });
    const onOpenChange = vi.fn();
    render(<AiSettingsDialog open onOpenChange={onOpenChange} />);

    const deployment = await screen.findByLabelText("Deployment");
    expect(deployment).toHaveValue("gpt-4o");
    await userEvent.clear(deployment);
    await userEvent.type(deployment, "gpt-5");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(invocationsOf("save_ai_settings")[0]).toMatchObject({
      request: { deployment: "gpt-5", api_key: null },
    });
  });

  it("starts an empty form when nothing is configured", async () => {
    routeInvoke({ get_ai_settings: null });
    render(<AiSettingsDialog open onOpenChange={vi.fn()} />);

    expect(await screen.findByLabelText("Endpoint")).toHaveValue("");
    expect(screen.queryByRole("button", { name: "Remove" })).toBeNull();
  });

  it("closes on cancel", async () => {
    routeInvoke({ get_ai_settings: saved });
    const onOpenChange = vi.fn();
    render(<AiSettingsDialog open onOpenChange={onOpenChange} />);

    await userEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });

  it("offers a retry when loading fails", async () => {
    routeInvoke({});
    failCommand("get_ai_settings", "store locked");
    render(<AiSettingsDialog open onOpenChange={vi.fn()} />);

    expect(await screen.findByText(/store locked/)).toBeInTheDocument();
    routeInvoke({ get_ai_settings: saved });
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByLabelText("Deployment")).toHaveValue("gpt-4o");
  });
});
