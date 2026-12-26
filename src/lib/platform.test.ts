import { describe, expect, it } from "vitest";
import { applyPlatform, detectPlatform } from "./platform";

describe("detectPlatform", () => {
  it("detects macOS from a Safari user agent", () => {
    expect(
      detectPlatform("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15"),
    ).toBe("macos");
  });

  it("detects macOS on Apple Silicon", () => {
    expect(detectPlatform("Mozilla/5.0 (Macintosh; ARM Mac OS X)")).toBe("macos");
  });

  it("detects Windows", () => {
    expect(detectPlatform("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")).toBe("windows");
  });

  it("falls back to linux for anything else", () => {
    expect(detectPlatform("Mozilla/5.0 (X11; Ubuntu; Linux x86_64)")).toBe("linux");
    expect(detectPlatform("")).toBe("linux");
  });
});

describe("applyPlatform", () => {
  it("sets data-platform on the document element", () => {
    const doc = document.implementation.createHTMLDocument("t");
    Object.defineProperty(doc, "defaultView", {
      value: { navigator: { userAgent: "Macintosh; Intel Mac OS X 10_15_7" } },
      configurable: true,
    });

    const result = applyPlatform(doc);

    expect(result).toBe("macos");
    expect(doc.documentElement.getAttribute("data-platform")).toBe("macos");
  });
});
