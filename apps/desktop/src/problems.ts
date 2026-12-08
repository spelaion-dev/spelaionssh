// A file that does not load, worded in the interface's language (SSH-153): where it is, then
// why, from the typed reason the configuration gives. What the system or the TOML reader said
// is shown as given, inside a sentence of ours.
import type { TFunction } from "i18next";
import type { FileProblemItem, ProblemReasonItem } from "./bindings";

/** `file:line:column`, as much of it as is known. */
export function whereOf(problem: FileProblemItem): string {
  if (problem.line == null) return problem.file;
  if (problem.column == null) return `${problem.file}:${problem.line}`;
  return `${problem.file}:${problem.line}:${problem.column}`;
}

/** Why, in a sentence of the interface's language. */
export function reasonText(t: TFunction<"shell">, reason: ProblemReasonItem): string {
  switch (reason.kind) {
    case "couldNotRead":
      return t("shell:problems.couldNotRead", { detail: reason.detail });
    case "folderCouldNotRead":
      return t("shell:problems.folderCouldNotRead", { detail: reason.detail });
    case "nameNotText":
      return t("shell:problems.nameNotText");
    case "unknownField":
      return t("shell:problems.unknownField", { field: reason.field });
    case "missingField":
      return t("shell:problems.missingField", { field: reason.field });
    case "toml":
      return t("shell:problems.toml", { detail: reason.detail });
    case "missingSchemaVersion":
      return t("shell:problems.missingSchemaVersion", { expected: reason.expected });
    case "newerVersion":
      return t("shell:problems.newerVersion", { found: reason.found, reads: reason.reads });
    case "wrongSchemaVersion":
      return reason.found == null
        ? t("shell:problems.wrongSchemaVersion", { expected: reason.expected })
        : t("shell:problems.wrongSchemaVersionFound", { expected: reason.expected, found: reason.found });
    case "other":
      return t("shell:problems.other", { detail: reason.detail });
    default: {
      const unknown: never = reason;
      return unknown;
    }
  }
}

/** The whole problem: where, then why. */
export function problemText(t: TFunction<"shell">, problem: FileProblemItem): string {
  return t("shell:problems.at", { where: whereOf(problem), reason: reasonText(t, problem.reason) });
}
