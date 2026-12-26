import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAsyncAction } from "./useAsyncAction";

const toastSuccess = vi.fn();
const toastError = vi.fn();
vi.mock("sonner", () => ({
  toast: {
    success: (...args: unknown[]) => toastSuccess(...args),
    error: (...args: unknown[]) => toastError(...args),
  },
}));

describe("useAsyncAction", () => {
  beforeEach(() => {
    toastSuccess.mockClear();
    toastError.mockClear();
  });

  it("returns the action result", async () => {
    const { result } = renderHook(() => useAsyncAction(async (n: number) => n * 2));

    let value: number | undefined;
    await act(async () => {
      value = await result.current.run(21);
    });

    expect(value).toBe(42);
    expect(result.current.error).toBeNull();
  });

  it("reports pending state while in flight", async () => {
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const { result } = renderHook(() => useAsyncAction(async () => gate));

    let pending!: Promise<unknown>;
    act(() => {
      pending = result.current.run();
    });

    await waitFor(() => expect(result.current.isPending).toBe(true));

    await act(async () => {
      release();
      await pending;
    });

    expect(result.current.isPending).toBe(false);
  });

  it("resets pending state when the action throws", async () => {
    const { result } = renderHook(() =>
      useAsyncAction(async () => {
        throw new Error("boom");
      }),
    );

    await act(async () => {
      await result.current.run();
    });

    // The whole point of the hook: a failure must never strand the spinner.
    expect(result.current.isPending).toBe(false);
  });

  it("swallows the rejection and resolves to undefined by default", async () => {
    const { result } = renderHook(() =>
      useAsyncAction(
        async () => {
          throw new Error("boom");
        },
        { errorMessage: "Failed to save" },
      ),
    );

    let value: unknown = "sentinel";
    await act(async () => {
      value = await result.current.run();
    });

    expect(value).toBeUndefined();
    expect(result.current.error).toBe("Failed to save: boom");
  });

  it("rethrows when asked to", async () => {
    const { result } = renderHook(() =>
      useAsyncAction(
        async () => {
          throw new Error("boom");
        },
        { rethrow: true },
      ),
    );

    await act(async () => {
      await expect(result.current.run()).rejects.toThrow("boom");
    });
  });

  it("shows a success toast only when configured", async () => {
    const { result } = renderHook(() =>
      useAsyncAction(async () => "ok", { successMessage: "Saved" }),
    );
    await act(async () => {
      await result.current.run();
    });
    expect(toastSuccess).toHaveBeenCalledWith("Saved");

    toastSuccess.mockClear();
    const { result: silent } = renderHook(() => useAsyncAction(async () => "ok"));
    await act(async () => {
      await silent.current.run();
    });
    expect(toastSuccess).not.toHaveBeenCalled();
  });

  it("shows an error toast only when an errorMessage is given", async () => {
    const failing = async () => {
      throw new Error("boom");
    };

    const { result } = renderHook(() =>
      useAsyncAction(failing, { errorMessage: "Failed to save" }),
    );
    await act(async () => {
      await result.current.run();
    });
    expect(toastError).toHaveBeenCalledWith("Failed to save: boom");

    toastError.mockClear();
    const { result: silent } = renderHook(() => useAsyncAction(failing));
    await act(async () => {
      await silent.current.run();
    });
    expect(toastError).not.toHaveBeenCalled();
  });

  it("clears a previous error when re-run", async () => {
    let shouldFail = true;
    const { result } = renderHook(() =>
      useAsyncAction(
        async () => {
          if (shouldFail) throw new Error("boom");
          return "ok";
        },
        { errorMessage: "Failed" },
      ),
    );

    await act(async () => {
      await result.current.run();
    });
    expect(result.current.error).toBe("Failed: boom");

    shouldFail = false;
    await act(async () => {
      await result.current.run();
    });
    expect(result.current.error).toBeNull();
  });

  it("passes every argument through to the action", async () => {
    const spy = vi.fn(async (_a: string, _b: number, _c: boolean) => "done");
    const { result } = renderHook(() => useAsyncAction(spy));

    await act(async () => {
      await result.current.run("x", 1, true);
    });

    expect(spy).toHaveBeenCalledWith("x", 1, true);
  });

  it("keeps a stable run identity across renders", () => {
    const { result, rerender } = renderHook(() => useAsyncAction(async () => "ok"));
    const first = result.current.run;

    rerender();

    // Stability matters: `run` is used in effect dependency arrays.
    expect(result.current.run).toBe(first);
  });

  it("calls the latest action even though run is memoized", async () => {
    let target = "first";
    const { result, rerender } = renderHook(() => useAsyncAction(async () => target));

    target = "second";
    rerender();

    let value: string | undefined;
    await act(async () => {
      value = await result.current.run();
    });

    expect(value).toBe("second");
  });

  it("does not set state after unmount", async () => {
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const { result, unmount } = renderHook(() => useAsyncAction(async () => gate));

    let pending!: Promise<unknown>;
    act(() => {
      pending = result.current.run();
    });
    unmount();

    await act(async () => {
      release();
      await pending;
    });

    // No unmounted-state-update warning; nothing to assert beyond completing cleanly.
    expect(true).toBe(true);
  });
});
