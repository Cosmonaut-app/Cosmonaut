import { check } from "@tauri-apps/plugin-updater";
import { render, waitFor } from "@testing-library/react";
import { toast } from "sonner";
import { beforeEach, describe, expect, it, type Mock, vi } from "vitest";
import { UpdatePrompt } from "./UpdatePrompt";

vi.mock("@tauri-apps/plugin-updater", () => ({ check: vi.fn() }));
vi.mock("@tauri-apps/plugin-process", () => ({ relaunch: vi.fn(async () => {}) }));
vi.mock("sonner", () => ({
  toast: Object.assign(vi.fn(), {
    loading: vi.fn(() => "toast-id"),
    error: vi.fn(),
  }),
}));

const checkMock = check as unknown as Mock;
const toastMock = toast as unknown as Mock;

describe("UpdatePrompt", () => {
  beforeEach(() => {
    checkMock.mockReset();
    toastMock.mockReset();
  });

  it("says nothing when the app is up to date", async () => {
    checkMock.mockResolvedValue(null);

    render(<UpdatePrompt />);

    await waitFor(() => expect(checkMock).toHaveBeenCalled());
    expect(toastMock).not.toHaveBeenCalled();
  });

  it("offers an update-and-restart action when a new version is out", async () => {
    checkMock.mockResolvedValue({ version: "3.1.0", downloadAndInstall: vi.fn(async () => {}) });

    render(<UpdatePrompt />);

    await waitFor(() => expect(toastMock).toHaveBeenCalled());
    const options = toastMock.mock.calls[0][1];
    expect(options.description).toContain("3.1.0");
    expect(options.action.label).toMatch(/update & restart/i);
  });
});
