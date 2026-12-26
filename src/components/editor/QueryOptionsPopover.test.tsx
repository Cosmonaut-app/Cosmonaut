import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { QueryTab } from "@/lib/types";
import { QueryOptionsPopover } from "./QueryOptionsPopover";

function tab(overrides: Partial<QueryTab> = {}): QueryTab {
  return {
    id: "tab-1",
    title: "items",
    connectionId: "conn-1",
    database: "orders",
    container: "items",
    partitionKeyPaths: ["/tenantId"],
    clientEncryptionPolicy: null,
    selectedPartitionKeyPath: "/tenantId",
    useCrossPartition: false,
    query: "SELECT * FROM c",
    partitionKeyValue: "",
    maxItems: 100,
    result: null,
    isExecuting: false,
    error: null,
    selectedDocumentIndex: null,
    editedDocument: null,
    resultView: "table",
    ...overrides,
  } as QueryTab;
}

async function openPopover() {
  await userEvent.click(screen.getByRole("button", { name: /options/i }));
}

describe("QueryOptionsPopover", () => {
  it("reports partition key edits through onChange", async () => {
    const onChange = vi.fn();
    render(<QueryOptionsPopover tab={tab()} onChange={onChange} />);
    await openPopover();

    const input = screen.getByPlaceholderText(/partition key value/i);
    await userEvent.type(input, "t1");

    expect(onChange).toHaveBeenCalledWith({ partitionKeyValue: "t" });
  });

  it("disables the partition key input for a cross-partition query", async () => {
    render(<QueryOptionsPopover tab={tab({ useCrossPartition: true })} onChange={vi.fn()} />);
    await openPopover();

    expect(screen.getByPlaceholderText(/cross-partition/i)).toBeDisabled();
  });

  it("toggles cross-partition through onChange", async () => {
    const onChange = vi.fn();
    render(<QueryOptionsPopover tab={tab()} onChange={onChange} />);
    await openPopover();

    await userEvent.click(screen.getByRole("checkbox"));

    expect(onChange).toHaveBeenCalledWith({ useCrossPartition: true });
  });

  it("offers a path picker only for hierarchical partition keys", async () => {
    const { unmount } = render(<QueryOptionsPopover tab={tab()} onChange={vi.fn()} />);
    await openPopover();
    // A single path is shown as static text, not a chooser.
    expect(screen.getByText("/tenantId")).toBeInTheDocument();
    unmount();

    render(
      <QueryOptionsPopover
        tab={tab({ partitionKeyPaths: ["/tenantId", "/userId"] })}
        onChange={vi.fn()}
      />,
    );
    await openPopover();
    expect(screen.getAllByRole("combobox").length).toBeGreaterThan(1);
  });

  it("shows the current result limit", async () => {
    render(<QueryOptionsPopover tab={tab({ maxItems: 250 })} onChange={vi.fn()} />);
    await openPopover();

    expect(screen.getByText("250 items")).toBeInTheDocument();
  });
});
