import { render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ThirdPartyNoticesDialog } from "./ThirdPartyNoticesDialog";

function answerWith(body: string) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => new Response(body)),
  );
}

describe("ThirdPartyNoticesDialog", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("shows the packaged notices", async () => {
    answerWith("THIRD-PARTY NOTICES\n\nreact 19.3.0 (MIT)");
    render(<ThirdPartyNoticesDialog open onOpenChange={vi.fn()} />);

    expect(await screen.findByText(/react 19\.3\.0 \(MIT\)/)).toBeInTheDocument();
  });

  it("explains why a development build has none", async () => {
    answerWith("<!doctype html><html></html>");
    render(<ThirdPartyNoticesDialog open onOpenChange={vi.fn()} />);

    expect(await screen.findByText(/generated when the app is packaged/)).toBeInTheDocument();
  });

  it("loads nothing until it is opened", () => {
    answerWith("THIRD-PARTY NOTICES");
    render(<ThirdPartyNoticesDialog open={false} onOpenChange={vi.fn()} />);

    expect(fetch).not.toHaveBeenCalled();
  });
});
