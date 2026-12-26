export type Platform = "macos" | "windows" | "linux";

/**
 * Tauri exposes no synchronous platform API on the frontend, and the async
 * `os` plugin would resolve after first paint — long enough to flash the
 * wrong chrome. The user agent is available immediately and is reliable
 * inside our own webview, where we control which platforms ship.
 */
export function detectPlatform(ua: string): Platform {
  if (/Mac|iPhone|iPad/i.test(ua)) return "macos";
  if (/Win/i.test(ua)) return "windows";
  return "linux";
}

export function applyPlatform(doc: Document = document): Platform {
  const ua = doc.defaultView?.navigator.userAgent ?? "";
  const platform = detectPlatform(ua);
  doc.documentElement.setAttribute("data-platform", platform);
  return platform;
}
