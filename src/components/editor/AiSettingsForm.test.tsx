import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AiSettingsInfo } from "@/lib/types";
import { failCommand, invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { AiSettingsForm } from "./AiSettingsForm";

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

describe("AiSettingsForm", () => {
  it("saves new Azure OpenAI settings", async () => {
    routeInvoke({ save_ai_settings: saved });
    const onSaved = vi.fn();
    render(<AiSettingsForm settings={null} onSaved={onSaved} onRemoved={vi.fn()} />);

    const save = screen.getByRole("button", { name: "Save" });
    expect(save).toBeDisabled();

    await userEvent.type(screen.getByLabelText("Endpoint"), "https://res.openai.azure.com");
    await userEvent.type(screen.getByLabelText("Deployment"), "gpt-4o");
    await userEvent.type(screen.getByLabelText("API key"), "secret");
    await userEvent.click(save);

    await waitFor(() => expect(onSaved).toHaveBeenCalledWith(saved));
    expect(invocationsOf("save_ai_settings")).toEqual([
      {
        request: {
          provider: "azure_openai",
          endpoint: "https://res.openai.azure.com",
          deployment: "gpt-4o",
          api_version: "2024-10-21",
          api: "chat_completions",
          auth_mode: "key",
          api_key: "secret",
        },
      },
    ]);
  });

  it("keeps the saved key when the field is left blank", async () => {
    routeInvoke({ save_ai_settings: saved });
    render(<AiSettingsForm settings={saved} onSaved={vi.fn()} onRemoved={vi.fn()} />);

    expect(screen.getByLabelText("API key")).toHaveValue("");
    expect(screen.getByLabelText("API key")).toHaveAttribute(
      "placeholder",
      expect.stringMatching(/Saved/),
    );
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(invocationsOf("save_ai_settings")).toHaveLength(1));
    expect(invocationsOf("save_ai_settings")[0]).toMatchObject({ request: { api_key: null } });
  });

  it("hides the API version for the Responses API and keeps the choice on save", async () => {
    const responses: AiSettingsInfo = { ...saved, api: "responses" };
    routeInvoke({ save_ai_settings: responses });
    render(<AiSettingsForm settings={responses} onSaved={vi.fn()} onRemoved={vi.fn()} />);

    expect(screen.queryByLabelText("API version")).toBeNull();
    expect(screen.getByText("/openai/v1/responses")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(invocationsOf("save_ai_settings")).toHaveLength(1));
    expect(invocationsOf("save_ai_settings")[0]).toMatchObject({ request: { api: "responses" } });
  });

  it("removes saved settings", async () => {
    routeInvoke({ delete_ai_settings: null });
    const onRemoved = vi.fn();
    render(<AiSettingsForm settings={saved} onSaved={vi.fn()} onRemoved={onRemoved} />);

    await userEvent.click(screen.getByRole("button", { name: "Remove" }));

    await waitFor(() => expect(onRemoved).toHaveBeenCalled());
  });

  it("keeps the settings when removing fails", async () => {
    routeInvoke({});
    failCommand("delete_ai_settings", "disk full");
    const onRemoved = vi.fn();
    render(<AiSettingsForm settings={saved} onSaved={vi.fn()} onRemoved={onRemoved} />);

    await userEvent.click(screen.getByRole("button", { name: "Remove" }));

    await waitFor(() => expect(invocationsOf("delete_ai_settings")).toHaveLength(1));
    expect(onRemoved).not.toHaveBeenCalled();
  });

  it("offers cancel only when there is somewhere to go back to", () => {
    const { unmount } = render(
      <AiSettingsForm settings={null} onSaved={vi.fn()} onRemoved={vi.fn()} />,
    );
    expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Remove" })).toBeNull();
    unmount();

    render(
      <AiSettingsForm settings={saved} onSaved={vi.fn()} onRemoved={vi.fn()} onCancel={vi.fn()} />,
    );
    expect(screen.getByRole("button", { name: "Cancel" })).toBeInTheDocument();
  });
});
