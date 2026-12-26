import { describe, expect, it } from "vitest";
import { describeError, formatError } from "./errors";

describe("formatError", () => {
  it("returns a thrown string as-is", () => {
    // Rust's AppError serializes to a bare string, so this is the common case.
    expect(formatError("Cosmos DB error: 404 Not Found")).toBe("Cosmos DB error: 404 Not Found");
  });

  it("unwraps an Error to its message, without the class prefix", () => {
    expect(formatError(new Error("container not found"))).toBe("container not found");
  });

  it("reads message off a plain object", () => {
    expect(formatError({ message: "wrapped failure" })).toBe("wrapped failure");
  });

  it("serializes objects that carry no message", () => {
    expect(formatError({ status: 404, body: "missing" })).toBe('{"status":404,"body":"missing"}');
  });

  it("falls back for empty and nullish values", () => {
    const fallback = "An unknown error occurred";
    expect(formatError("")).toBe(fallback);
    expect(formatError("   ")).toBe(fallback);
    expect(formatError(new Error(""))).toBe(fallback);
    expect(formatError(null)).toBe(fallback);
    expect(formatError(undefined)).toBe(fallback);
    expect(formatError({ message: "  " })).toBe(fallback);
  });

  it("survives values that cannot be serialized", () => {
    const circular: Record<string, unknown> = {};
    circular.self = circular;
    expect(formatError(circular)).toBe("An unknown error occurred");
  });

  it("stringifies other primitives", () => {
    expect(formatError(404)).toBe("404");
    expect(formatError(false)).toBe("false");
  });

  it("trims surrounding whitespace", () => {
    expect(formatError("  spaced  ")).toBe("spaced");
    expect(formatError(new Error("  spaced  "))).toBe("spaced");
  });
});

describe("describeError", () => {
  it("joins context and message with a colon", () => {
    expect(describeError("Failed to load policy", "not found")).toBe(
      "Failed to load policy: not found",
    );
  });

  it("does not double up the Error prefix", () => {
    // The bug this replaces: String(new Error("x")) yields "Error: x".
    expect(describeError("Failed to apply", new Error("bad policy"))).toBe(
      "Failed to apply: bad policy",
    );
  });
});
