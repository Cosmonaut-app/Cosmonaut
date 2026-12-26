/**
 * Normalizes anything thrown across the Tauri boundary into a displayable string.
 *
 * Rust's `AppError` serializes to a plain string, so a rejected `invoke` yields a
 * string rather than an `Error`. Components previously used `String(err)`, which
 * is correct for that case but renders a real `Error` as "Error: message" — the
 * redundant prefix then shows up in toasts. This collapses both shapes, plus the
 * `{ message }` objects some libraries throw, to just the message.
 */
export function formatError(error: unknown): string {
  if (typeof error === "string") return error.trim() || FALLBACK_MESSAGE;
  if (error instanceof Error) return error.message.trim() || FALLBACK_MESSAGE;

  if (error && typeof error === "object") {
    const { message } = error as { message?: unknown };
    // A `message` key is the author's own summary: honour it, and treat a blank
    // one as "no information" rather than dumping `{"message":"  "}` at the user.
    if (typeof message === "string") return message.trim() || FALLBACK_MESSAGE;
    try {
      return JSON.stringify(error);
    } catch {
      return FALLBACK_MESSAGE;
    }
  }

  if (error === null || error === undefined) return FALLBACK_MESSAGE;
  return String(error);
}

const FALLBACK_MESSAGE = "An unknown error occurred";

/**
 * Builds a user-facing message from a context prefix and a thrown value.
 *
 * Produces "Failed to load indexing policy: container not found" rather than the
 * doubled-up "Failed to load indexing policy: Error: container not found".
 */
export function describeError(context: string, error: unknown): string {
  return `${context}: ${formatError(error)}`;
}
