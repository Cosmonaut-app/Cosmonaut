import { getVersion } from "@tauri-apps/api/app";
import { renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppVersion } from "./useAppVersion";

describe("useAppVersion", () => {
  beforeEach(() => {
    vi.mocked(getVersion).mockReset();
  });

  it("resolves to the version reported by the Tauri runtime", async () => {
    vi.mocked(getVersion).mockResolvedValue("1.2.3");

    const { result } = renderHook(() => useAppVersion());

    expect(result.current).toBeNull();
    await waitFor(() => expect(result.current).toBe("1.2.3"));
  });

  it("stays null when getVersion rejects", async () => {
    vi.mocked(getVersion).mockRejectedValue(new Error("not running in Tauri"));

    const { result } = renderHook(() => useAppVersion());

    await waitFor(() => expect(vi.mocked(getVersion)).toHaveBeenCalled());
    expect(result.current).toBeNull();
  });
});
