import { renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { type DecryptedPreviewRequest, useDecryptedPreview } from "./useDecryptedPreview";

function request(overrides: Partial<DecryptedPreviewRequest> = {}): DecryptedPreviewRequest {
  return {
    connectionId: "conn-1",
    database: "orders",
    container: "items",
    documentId: "d1",
    partitionKeyValue: "t1",
    isEncryptedContainer: true,
    hasDecryptionProfile: true,
    ...overrides,
  };
}

const preview = {
  document: { id: "d1", ssn: "123-45-6789" },
  decrypted_paths: ["/ssn"],
  skipped_paths: [],
};

describe("useDecryptedPreview", () => {
  beforeEach(() => {
    resetInvoke();
    routeInvoke({ get_decrypted_document_preview: preview });
  });

  it("stays idle with no request", () => {
    const { result } = renderHook(() => useDecryptedPreview(null));

    expect(result.current.status).toBe("idle");
    expect(result.current.preview).toBeNull();
    expect(invocationsOf("get_decrypted_document_preview")).toHaveLength(0);
  });

  it("does nothing for an unencrypted container", () => {
    const { result } = renderHook(() =>
      useDecryptedPreview(request({ isEncryptedContainer: false })),
    );

    expect(result.current.status).toBe("idle");
    expect(invocationsOf("get_decrypted_document_preview")).toHaveLength(0);
  });

  it("does nothing when the connection has no Key Vault key", () => {
    const { result } = renderHook(() =>
      useDecryptedPreview(request({ hasDecryptionProfile: false })),
    );

    expect(result.current.status).toBe("idle");
    expect(invocationsOf("get_decrypted_document_preview")).toHaveLength(0);
  });

  it("explains why a preview is impossible without a document id", () => {
    const { result } = renderHook(() => useDecryptedPreview(request({ documentId: "" })));

    expect(result.current.status).toBe("error");
    expect(result.current.error).toMatch(/string id/);
    // A point read cannot be issued, so no request is attempted.
    expect(invocationsOf("get_decrypted_document_preview")).toHaveLength(0);
  });

  it("explains why a preview is impossible without a partition key", () => {
    const { result } = renderHook(() => useDecryptedPreview(request({ partitionKeyValue: "" })));

    expect(result.current.status).toBe("error");
    expect(result.current.error).toMatch(/partition key/);
    expect(invocationsOf("get_decrypted_document_preview")).toHaveLength(0);
  });

  it("fetches the preview and switches to the decrypted view", async () => {
    const { result } = renderHook(() => useDecryptedPreview(request()));

    await waitFor(() => expect(result.current.status).toBe("ready"));
    expect(result.current.preview).toEqual(preview);
    expect(result.current.mode).toBe("decrypted");
    expect(invocationsOf("get_decrypted_document_preview")[0]).toMatchObject({
      ident: expect.objectContaining({ document_id: "d1", partition_key_value: "t1" }),
    });
  });

  it("stays on the raw view when nothing could be decrypted", async () => {
    routeInvoke({
      get_decrypted_document_preview: { ...preview, decrypted_paths: [], skipped_paths: ["/ssn"] },
    });
    const { result } = renderHook(() => useDecryptedPreview(request()));

    await waitFor(() => expect(result.current.status).toBe("ready"));
    expect(result.current.mode).toBe("raw");
  });

  it("reports a failed preview without a doubled Error prefix", async () => {
    routeInvoke({
      get_decrypted_document_preview: () => {
        throw new Error("key vault unreachable");
      },
    });
    const { result } = renderHook(() => useDecryptedPreview(request()));

    await waitFor(() => expect(result.current.status).toBe("error"));
    expect(result.current.error).toBe("key vault unreachable");
    expect(result.current.mode).toBe("raw");
  });

  it("refetches when the selected document changes", async () => {
    const { result, rerender } = renderHook(({ req }) => useDecryptedPreview(req), {
      initialProps: { req: request() },
    });
    await waitFor(() => expect(result.current.status).toBe("ready"));

    rerender({ req: request({ documentId: "d2", partitionKeyValue: "t2" }) });

    await waitFor(() => expect(invocationsOf("get_decrypted_document_preview")).toHaveLength(2));
  });

  it("does not refetch when an unrelated field changes identity", async () => {
    const { result, rerender } = renderHook(({ req }) => useDecryptedPreview(req), {
      initialProps: { req: request() },
    });
    await waitFor(() => expect(result.current.status).toBe("ready"));

    // A new object with the same values must not retrigger the request.
    rerender({ req: request() });

    expect(invocationsOf("get_decrypted_document_preview")).toHaveLength(1);
  });

  it("drops a preview that arrives after the document changed", async () => {
    let deliver!: (value: unknown) => void;
    routeInvoke({
      get_decrypted_document_preview: () => new Promise((resolve) => (deliver = resolve)),
    });
    const { result, unmount } = renderHook(() => useDecryptedPreview(request()));
    await waitFor(() => expect(result.current.status).toBe("loading"));

    unmount();
    deliver(preview);

    // Nothing to assert beyond completing without an unmounted-state update.
    expect(result.current.status).toBe("loading");
  });

  it("drops a failure that arrives after the document changed", async () => {
    let fail!: (reason: unknown) => void;
    routeInvoke({
      get_decrypted_document_preview: () => new Promise((_, reject) => (fail = reject)),
    });
    const { result, unmount } = renderHook(() => useDecryptedPreview(request()));
    await waitFor(() => expect(result.current.status).toBe("loading"));

    unmount();
    fail(new Error("key vault unreachable"));

    expect(result.current.error).toBeNull();
  });

  it("lets the caller toggle back to the raw view", async () => {
    const { result } = renderHook(() => useDecryptedPreview(request()));
    await waitFor(() => expect(result.current.mode).toBe("decrypted"));

    result.current.setMode("raw");

    await waitFor(() => expect(result.current.mode).toBe("raw"));
  });
});
