import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { IndexingPolicySnapshot } from "@/lib/types";
import { useQueryStore } from "@/stores/queryStore";
import { makeTab, resetStores } from "@/test/factories";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { IndexAdvisorPanel } from "./IndexAdvisorPanel";

vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

/** A policy that indexes everything but orders nothing — the advisor has work. */
const snapshot: IndexingPolicySnapshot = {
  database: "orders",
  container: "items",
  indexing_policy: {
    indexingMode: "consistent",
    includedPaths: [{ path: "/*" }],
    excludedPaths: [],
    compositeIndexes: [],
  },
  etag: '"etag-1"',
};

/** A query whose ORDER BY needs a composite index the container lacks. */
const orderedQuery =
  'SELECT * FROM c WHERE c.status = "open" ORDER BY c.createdAt DESC, c.total ASC';

function seedTab(query = orderedQuery) {
  const tab = makeTab({ query });
  useQueryStore.setState({ tabs: [tab], activeTabId: tab.id } as never);
}

describe("IndexAdvisorPanel", () => {
  beforeEach(() => {
    resetInvoke();
    resetStores();
    routeInvoke({ get_container_indexing_policy: snapshot });
  });

  it("renders nothing without an active tab", () => {
    const { container } = render(<IndexAdvisorPanel />);

    expect(container).toBeEmptyDOMElement();
  });

  it("suggests a policy change for the active container", async () => {
    seedTab();
    render(<IndexAdvisorPanel />);

    expect(await screen.findByText("Ready to apply")).toBeInTheDocument();
    expect(invocationsOf("get_container_indexing_policy")).toEqual([
      { ident: { connection_id: "conn-1", database: "orders", container: "items" } },
    ]);
  });

  it("applies the suggested policy", async () => {
    routeInvoke({
      get_container_indexing_policy: snapshot,
      apply_container_indexing_policy: snapshot,
    });
    seedTab();
    render(<IndexAdvisorPanel />);
    await screen.findByText("Ready to apply");

    await userEvent.click(screen.getByRole("button", { name: /apply to container/i }));

    const dialog = await screen.findByRole("dialog");
    await userEvent.click(within(dialog).getByRole("button", { name: /^apply/i }));

    await waitFor(() => expect(invocationsOf("apply_container_indexing_policy")).toHaveLength(1));
  });
});
