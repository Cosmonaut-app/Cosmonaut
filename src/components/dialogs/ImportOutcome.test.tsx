import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { ImportResult } from "@/lib/types";
import { ImportOutcome } from "./ImportOutcome";

function result(overrides: Partial<ImportResult> = {}): ImportResult {
  return {
    imported_count: 10,
    failed_count: 0,
    errors: [],
    request_charge: 25.5,
    duration_ms: 1500,
    ...overrides,
  } as ImportResult;
}

describe("ImportOutcome", () => {
  it("reports a clean import without failure sections", () => {
    render(<ImportOutcome result={result()} />);

    expect(screen.getByText("10")).toBeInTheDocument();
    expect(screen.queryByText(/Failed:/)).not.toBeInTheDocument();
    expect(screen.queryByText("Likely causes")).not.toBeInTheDocument();
  });

  it("says where the backup is when a recreate could not restore everything", () => {
    render(
      <ImportOutcome
        result={result({ failed_count: 1, backup_path: "/data/backups/items.json" })}
      />,
    );
    expect(screen.getByText("/data/backups/items.json")).toBeInTheDocument();
  });

  it("shows RU cost and duration", () => {
    render(<ImportOutcome result={result()} />);
    expect(screen.getByText(/25\.50 RU/)).toBeInTheDocument();
    expect(screen.getByText(/1\.5s/)).toBeInTheDocument();
  });

  it("reports failures with an explanation", () => {
    render(
      <ImportOutcome
        result={result({
          imported_count: 8,
          failed_count: 2,
          errors: ["Document d1: 409 Conflict", "Document d2: 409 Conflict"],
        })}
      />,
    );

    expect(screen.getByText("2")).toBeInTheDocument();
    expect(screen.getByText("Likely causes")).toBeInTheDocument();
    expect(screen.getByText(/already exist/)).toBeInTheDocument();
  });

  it("truncates a long error list and says how many were hidden", () => {
    const errors = Array.from({ length: 25 }, (_, i) => `Document e${i}: failed`);
    render(<ImportOutcome result={result({ failed_count: 25, errors })} />);

    expect(screen.getByText("Document e0: failed")).toBeInTheDocument();
    expect(screen.queryByText("Document e24: failed")).not.toBeInTheDocument();
    expect(screen.getByText(/and 5 more/)).toBeInTheDocument();
  });

  it("formats large counts with separators", () => {
    render(<ImportOutcome result={result({ imported_count: 1234567 })} />);
    expect(screen.getByText("1,234,567")).toBeInTheDocument();
  });
});
