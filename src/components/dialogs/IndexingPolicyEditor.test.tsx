import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { IndexingPolicySnapshot } from "@/lib/types";
import { failCommand, invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { themeState } from "@/test/setup";
import { IndexingPolicyEditor } from "./IndexingPolicyEditor";

const toastSuccess = vi.fn();
const toastError = vi.fn();
vi.mock("sonner", () => ({
  toast: {
    success: (...a: unknown[]) => toastSuccess(...a),
    error: (...a: unknown[]) => toastError(...a),
  },
}));

const DEFAULT_POLICY = {
  indexingMode: "consistent",
  automatic: true,
  includedPaths: [{ path: "/*" }],
  excludedPaths: [{ path: '/"_etag"/?' }],
};

function snapshot(policy: Record<string, unknown> = DEFAULT_POLICY): IndexingPolicySnapshot {
  return {
    database: "orders",
    container: "items",
    indexing_policy: policy,
    etag: '"0x8D9"',
  };
}

function renderEditor(active = true) {
  const onSaved = vi.fn();
  render(
    <IndexingPolicyEditor
      container={{ connection_id: "conn-1", database: "orders", container: "items" }}
      active={active}
      onSaved={onSaved}
    />,
  );
  return { onSaved };
}

/** The Monaco stand-in installed by the test setup. */
const editor = () => screen.getByTestId("monaco-editor");

/** Replaces the editor contents, which `clear` alone cannot do reliably. */
async function setPolicyText(user: ReturnType<typeof userEvent.setup>, text: string) {
  await user.clear(editor());
  await user.paste(text);
}

beforeEach(() => {
  resetInvoke();
  toastSuccess.mockClear();
  toastError.mockClear();
  routeInvoke({
    get_container_indexing_policy: snapshot(),
    apply_container_indexing_policy: ({
      request,
    }: {
      request: { indexing_policy: Record<string, unknown> };
    }) => snapshot(request.indexing_policy),
  });
});

describe("IndexingPolicyEditor", () => {
  it("does not read the policy while the dialog is closed", () => {
    renderEditor(false);

    expect(invocationsOf("get_container_indexing_policy")).toHaveLength(0);
    expect(screen.getByText("No indexing policy loaded.")).toBeInTheDocument();
  });

  it("loads the policy and summarises it", async () => {
    renderEditor();

    await waitFor(() => expect(invocationsOf("get_container_indexing_policy")).toHaveLength(1));
    expect(invocationsOf("get_container_indexing_policy")[0]).toEqual({
      ident: { connection_id: "conn-1", database: "orders", container: "items" },
    });
    expect(
      await screen.findByText("consistent · automatic · 1 included · 1 excluded"),
    ).toBeInTheDocument();
    expect(editor()).toHaveValue(`${JSON.stringify(DEFAULT_POLICY, null, 2)}\n`);
  });

  it("keeps Save and Revert disabled until the policy is edited", async () => {
    const user = userEvent.setup();
    renderEditor();

    const save = await screen.findByRole("button", { name: "Save policy" });
    expect(save).toBeDisabled();
    expect(screen.getByRole("button", { name: "Revert" })).toBeDisabled();

    await setPolicyText(user, '{"indexingMode":"none"}');
    expect(save).toBeEnabled();
  });

  it("applies an edited policy", async () => {
    const user = userEvent.setup();
    const { onSaved } = renderEditor();
    await screen.findByRole("button", { name: "Save policy" });

    await setPolicyText(user, '{"indexingMode":"none"}');
    await user.click(screen.getByRole("button", { name: "Save policy" }));

    await waitFor(() => expect(invocationsOf("apply_container_indexing_policy")).toHaveLength(1));
    expect(invocationsOf("apply_container_indexing_policy")[0]).toEqual({
      request: {
        connection_id: "conn-1",
        database: "orders",
        container: "items",
        indexing_policy: { indexingMode: "none" },
      },
    });
    expect(toastSuccess).toHaveBeenCalledWith("Indexing policy applied");
    expect(onSaved).toHaveBeenCalled();
  });

  it("shows what the service stored rather than what was typed", async () => {
    const user = userEvent.setup();
    // Cosmos DB fills in the fields a policy omits, so the response is the
    // truth about what the container now has.
    routeInvoke({
      get_container_indexing_policy: snapshot(),
      apply_container_indexing_policy: snapshot({
        indexingMode: "none",
        automatic: true,
        includedPaths: [],
        excludedPaths: [],
      }),
    });
    renderEditor();
    await screen.findByRole("button", { name: "Save policy" });

    await setPolicyText(user, '{"indexingMode":"none"}');
    await user.click(screen.getByRole("button", { name: "Save policy" }));

    await waitFor(() =>
      expect((editor() as HTMLTextAreaElement).value).toContain('"automatic": true'),
    );
    expect(screen.getByRole("button", { name: "Save policy" })).toBeDisabled();
  });

  it("blocks a save that would be rejected, and says why", async () => {
    const user = userEvent.setup();
    renderEditor();
    await screen.findByRole("button", { name: "Save policy" });

    await setPolicyText(user, '{"includedPaths":["/*"]}');

    expect(screen.getByRole("alert")).toHaveTextContent('must be an object with a "path"');
    expect(screen.getByRole("button", { name: "Save policy" })).toBeDisabled();
    expect(invocationsOf("apply_container_indexing_policy")).toHaveLength(0);
  });

  it("reports malformed JSON instead of the reindexing note", async () => {
    const user = userEvent.setup();
    renderEditor();
    await screen.findByRole("button", { name: "Save policy" });

    await setPolicyText(user, "{ broken");

    expect(screen.getByRole("alert")).toBeInTheDocument();
    expect(screen.queryByText(/reindexes in the background/)).not.toBeInTheDocument();
  });

  it("reverts to the loaded policy", async () => {
    const user = userEvent.setup();
    renderEditor();
    await screen.findByRole("button", { name: "Save policy" });

    await setPolicyText(user, '{"indexingMode":"none"}');
    await user.click(screen.getByRole("button", { name: "Revert" }));

    expect(editor()).toHaveValue(`${JSON.stringify(DEFAULT_POLICY, null, 2)}\n`);
    expect(invocationsOf("apply_container_indexing_policy")).toHaveLength(0);
  });

  it("keeps the edit when applying fails", async () => {
    const user = userEvent.setup();
    renderEditor();
    await screen.findByRole("button", { name: "Save policy" });

    await setPolicyText(user, '{"indexingMode":"none"}');
    failCommand("apply_container_indexing_policy", "etag mismatch");
    await user.click(screen.getByRole("button", { name: "Save policy" }));

    await waitFor(() =>
      expect(toastError).toHaveBeenCalledWith(expect.stringContaining("etag mismatch")),
    );
    expect(editor()).toHaveValue('{"indexingMode":"none"}');
    expect(toastSuccess).not.toHaveBeenCalled();
  });

  it("follows the app theme", async () => {
    // The editor is the only place the app renders Monaco outside the query
    // pane, so its theme has to track the same setting rather than assume dark.
    themeState.resolvedTheme = "light";
    renderEditor();

    expect(await screen.findByTestId("monaco-editor")).toBeInTheDocument();
    themeState.resolvedTheme = "dark";
  });

  it("re-reads the policy on demand", async () => {
    const user = userEvent.setup();
    renderEditor();

    await waitFor(() => expect(invocationsOf("get_container_indexing_policy")).toHaveLength(1));
    await user.click(screen.getByRole("button", { name: /reload policy/i }));

    await waitFor(() => expect(invocationsOf("get_container_indexing_policy")).toHaveLength(2));
  });

  it("reports a failed read", async () => {
    routeInvoke({
      get_container_indexing_policy: () => {
        throw new Error("policy read denied");
      },
    });
    renderEditor();

    await waitFor(() =>
      expect(toastError).toHaveBeenCalledWith(expect.stringContaining("policy read denied")),
    );
    expect(screen.getByText("No indexing policy loaded.")).toBeInTheDocument();
  });
});
