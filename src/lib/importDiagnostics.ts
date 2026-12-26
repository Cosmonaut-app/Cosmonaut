/**
 * Turns raw per-document Cosmos DB import errors into a short list of
 * plain-language causes.
 *
 * An import of thousands of documents can emit thousands of near-identical
 * errors; this collapses them into the handful of distinct reasons worth acting
 * on, so the dialog can lead with "what went wrong" instead of a wall of text.
 */

type FailureRule = {
  /** HTTP status codes identifying this class, matched as whole numbers. */
  statusCodes?: number[];
  /** Lowercased phrases identifying this class, matched as substrings. */
  phrases?: string[];
  explanation: string;
};

const FAILURE_RULES: FailureRule[] = [
  {
    statusCodes: [409],
    phrases: ["conflict", "already exists"],
    explanation: "Some documents already exist in the target with the same id + partition key.",
  },
  {
    phrases: ["partition key", "partitionkey"],
    explanation:
      "Some documents have missing or invalid partition-key values for the target container schema.",
  },
  {
    statusCodes: [413],
    phrases: ["too large", "2mb"],
    explanation: "Some documents exceed Cosmos DB item size limits.",
  },
  {
    statusCodes: [429],
    phrases: ["throttle", "rate limit"],
    explanation:
      "Import was throttled for part of the run (RU pressure); retrying can recover transient failures.",
  },
  {
    statusCodes: [401, 403],
    phrases: ["unauthorized", "forbidden"],
    explanation: "Authorization or permission issues blocked some writes.",
  },
];

/**
 * Tests whether a status code appears as a standalone number.
 *
 * Plain substring matching produced false positives: the error
 * "Document d413: 409 Conflict" contains "413" inside the document id and was
 * wrongly reported as an item-size failure. Requiring that the code not be
 * adjacent to a word character or hyphen confines the match to a real status
 * code while still allowing surrounding punctuation like "(429)" or "status=413".
 */
function mentionsStatusCode(error: string, code: number): boolean {
  return new RegExp(`(?<![\\w-])${code}(?![\\w-])`).test(error);
}

function matchesRule(rule: FailureRule, errors: string[]): boolean {
  return errors.some(
    (error) =>
      (rule.phrases?.some((phrase) => error.includes(phrase)) ?? false) ||
      (rule.statusCodes?.some((code) => mentionsStatusCode(error, code)) ?? false),
  );
}

const FALLBACK_EXPLANATION =
  "See the error list below for exact per-document failures returned by Cosmos DB.";

/**
 * Returns one explanation per matched failure class, in rule order.
 *
 * When errors exist but none match a known class, returns a single pointer to
 * the raw list rather than an empty array — an empty result would render as a
 * blank "why this failed" section.
 */
export function buildFailureExplanations(errors: string[]): string[] {
  if (errors.length === 0) return [];

  const normalized = errors.map((error) => error.toLowerCase());
  const reasons = FAILURE_RULES.filter((rule) => matchesRule(rule, normalized)).map(
    (rule) => rule.explanation,
  );

  return reasons.length > 0 ? reasons : [FALLBACK_EXPLANATION];
}
