// The person's values that need no window (SSH-85, TEAM-8): whether a connection has anything
// to ask before it opens, and the variables typed, ready to save. What is asked and what is
// saved is the core's; a secret never passes through here.
import type { MissingValuesItem } from "./bindings";

/** Whether the connection asks for anything before it opens. */
export function asksValues(missing: MissingValuesItem): boolean {
  return missing.variables.length > 0 || missing.secrets.length > 0;
}

/** The variables typed, trimmed, by name; `null` while one asked is still empty. */
export function typedVariables(
  asked: readonly string[],
  typed: Readonly<Record<string, string>>,
): Record<string, string> | null {
  const values: Record<string, string> = {};
  for (const name of asked) {
    const value = (typed[name] ?? "").trim();
    if (value === "") return null;
    values[name] = value;
  }
  return values;
}
