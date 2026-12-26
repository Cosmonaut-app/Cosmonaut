import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { describeError } from "@/lib/errors";

export type AsyncActionOptions = {
  /** Prefix for the error toast, e.g. "Failed to apply indexing policy". Omit to suppress the toast. */
  errorMessage?: string;
  /** Toast shown on success. Omit for silent success. */
  successMessage?: string;
  /** Rethrow after reporting, for callers that need to branch on failure. Defaults to false. */
  rethrow?: boolean;
};

export type AsyncAction<TArgs extends unknown[], TResult> = {
  /** Runs the action. Resolves to the result, or `undefined` if it failed. */
  run: (...args: TArgs) => Promise<TResult | undefined>;
  isPending: boolean;
  /** Message from the most recent failure, cleared when the action is re-run. */
  error: string | null;
};

/**
 * Wraps an async operation with pending state, error capture, and toast reporting.
 *
 * Replaces the hand-rolled `setPending(true)` / try / `toast.error` / `finally`
 * blocks that were repeated across components — those diverged in whether they
 * reset pending state on failure, which is how a spinner gets stuck forever.
 * Here the reset is unconditional.
 *
 * State updates are skipped after unmount, so an action still in flight when a
 * dialog closes cannot warn about setting state on an unmounted component.
 */
export function useAsyncAction<TArgs extends unknown[], TResult>(
  action: (...args: TArgs) => Promise<TResult>,
  options: AsyncActionOptions = {},
): AsyncAction<TArgs, TResult> {
  const [isPending, setIsPending] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const isMounted = useRef(true);
  useEffect(() => {
    isMounted.current = true;
    return () => {
      isMounted.current = false;
    };
  }, []);

  // Keep the latest action and options without making `run` a new function on
  // every render, so it stays safe to use in effect dependency lists.
  const actionRef = useRef(action);
  actionRef.current = action;
  const optionsRef = useRef(options);
  optionsRef.current = options;

  const run = useCallback(async (...args: TArgs): Promise<TResult | undefined> => {
    const { errorMessage, successMessage, rethrow } = optionsRef.current;

    setIsPending(true);
    setError(null);
    try {
      const result = await actionRef.current(...args);
      if (successMessage) toast.success(successMessage);
      return result;
    } catch (err) {
      const message = errorMessage ? describeError(errorMessage, err) : describeError("Error", err);
      if (isMounted.current) setError(message);
      if (errorMessage) toast.error(message);
      if (rethrow) throw err;
      return undefined;
    } finally {
      if (isMounted.current) setIsPending(false);
    }
  }, []);

  return { run, isPending, error };
}
