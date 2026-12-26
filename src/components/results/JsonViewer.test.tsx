import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { makeResult, makeTab, resetStores, seedTabs } from "@/test/factories";
import { JsonViewer } from "./JsonViewer";

describe("JsonViewer", () => {
  beforeEach(resetStores);

  it("renders nothing with no documents", () => {
    seedTabs([makeTab({ result: makeResult({ documents: [] }) })]);
    const { container } = render(<JsonViewer />);
    expect(container).toBeEmptyDOMElement();
  });

  it("renders nothing before a query has run", () => {
    seedTabs([makeTab({ result: null })]);
    const { container } = render(<JsonViewer />);
    expect(container).toBeEmptyDOMElement();
  });

  it("pretty-prints the result documents", () => {
    seedTabs([makeTab({ result: makeResult({ documents: [{ id: "d1", n: 1 }], count: 1 }) })]);
    render(<JsonViewer />);

    const value = (screen.getByTestId("monaco-editor") as HTMLTextAreaElement).value;
    expect(value).toContain('"id": "d1"');
    // Two-space indentation confirms the pretty-print, not a compact dump.
    expect(value).toContain("\n  {");
  });
});
