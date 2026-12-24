// A file that does not load, worded in the interface's language (SSH-153): where it is, then
// why, from the typed reason the configuration gives. What the system or the TOML reader said
// is shown as given, inside a sentence of ours.
import type { TFunction } from "i18next";
import type { FileProblemItem, ProblemReasonItem } from "./bindings";
import { sayText, type StateText } from "./sessionState.ts";

/** `file:line:column`, as much of it as is known. */
export function whereOf(problem: FileProblemItem): string {
  if (problem.line == null) return problem.file;
  if (problem.column == null) return `${problem.file}:${problem.line}`;
  return `${problem.file}:${problem.line}:${problem.column}`;
}

/** Why, as a text of the interface's language: its key and values. */
export function reasonSaid(reason: ProblemReasonItem): StateText {
  switch (reason.kind) {
    case "couldNotRead":
      return { key: "problems.couldNotRead", values: { detail: reason.detail } };
    case "folderCouldNotRead":
      return { key: "problems.folderCouldNotRead", values: { detail: reason.detail } };
    case "nameNotText":
      return { key: "problems.nameNotText", values: {} };
    case "unknownField":
      return { key: "problems.unknownField", values: { field: reason.field } };
    case "missingField":
      return { key: "problems.missingField", values: { field: reason.field } };
    case "toml":
      return { key: "problems.toml", values: { detail: reason.detail } };
    case "missingSchemaVersion":
      return { key: "problems.missingSchemaVersion", values: { expected: String(reason.expected) } };
    case "newerVersion":
      return { key: "problems.newerVersion", values: { found: reason.found, reads: String(reason.reads) } };
    case "wrongSchemaVersion":
      return reason.found == null
        ? { key: "problems.wrongSchemaVersion", values: { expected: String(reason.expected) } }
        : { key: "problems.wrongSchemaVersionFound", values: { expected: String(reason.expected), found: reason.found } };
    case "maskTooMany":
      return { key: "problems.maskTooMany", values: { type: reason.type_id, max: String(reason.max) } };
    case "maskEmpty":
      return { key: "problems.maskEmpty", values: { type: reason.type_id, number: String(reason.number) } };
    case "maskTooLong":
      return {
        key: "problems.maskTooLong",
        values: { type: reason.type_id, number: String(reason.number), pattern: reason.pattern, max: String(reason.max) },
      };
    case "maskHiddenCharacters":
      return {
        key: "problems.maskHiddenCharacters",
        values: { type: reason.type_id, number: String(reason.number), pattern: reason.pattern },
      };
    case "other":
      return { key: "problems.other", values: { detail: reason.detail } };
    default: {
      const unknown: never = reason;
      return unknown;
    }
  }
}

/** The whole problem as a text: where, then why. */
export function problemSaid(problem: FileProblemItem): StateText {
  return { key: "problems.at", values: { where: whereOf(problem) }, lists: { reason: [reasonSaid(problem.reason)] } };
}

/** Why, in a sentence of the interface's language. */
export function reasonText(t: TFunction<"shell">, reason: ProblemReasonItem): string {
  return sayText(t, reasonSaid(reason));
}

/** The whole problem: where, then why. */
export function problemText(t: TFunction<"shell">, problem: FileProblemItem): string {
  return sayText(t, problemSaid(problem));
}
