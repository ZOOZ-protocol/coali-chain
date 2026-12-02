/** A confirmed welcome transfer means this account was already paid. Never pay a second gift. */
export function welcomeAction(existing) {
  if (!Array.isArray(existing)) return "skip";
  return existing.length > 0 ? "skip" : "pay";
}
