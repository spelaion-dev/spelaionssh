// "Could not <action>: <detail>" (docs/ui-guidelines.md, "Errors"), for a command's error.
import type { TFunction } from "i18next";
import type { CommandError } from "./bindings";
import { errorDetail } from "./connections";

/** What was being done when a command failed. */
export type Action =
  | "list"
  | "read"
  | "save"
  | "duplicate"
  | "delete"
  | "move"
  | "open"
  | "answer"
  | "test"
  | "readProfiles"
  | "saveProfile"
  | "deleteProfile"
  | "readSettings"
  | "saveSettings";

function actionText(t: TFunction<"shell">, action: Action): string {
  switch (action) {
    case "list":
      return t("shell:errors.actions.list");
    case "read":
      return t("shell:errors.actions.read");
    case "save":
      return t("shell:errors.actions.save");
    case "duplicate":
      return t("shell:errors.actions.duplicate");
    case "delete":
      return t("shell:errors.actions.delete");
    case "move":
      return t("shell:errors.actions.move");
    case "open":
      return t("shell:errors.actions.open");
    case "answer":
      return t("shell:errors.actions.answer");
    case "test":
      return t("shell:errors.actions.test");
    case "readProfiles":
      return t("shell:errors.actions.readProfiles");
    case "saveProfile":
      return t("shell:errors.actions.saveProfile");
    case "deleteProfile":
      return t("shell:errors.actions.deleteProfile");
    case "readSettings":
      return t("shell:errors.actions.readSettings");
    case "saveSettings":
      return t("shell:errors.actions.saveSettings");
    default: {
      const unknown: never = action;
      return unknown;
    }
  }
}

export function errorText(t: TFunction<"shell">, action: Action, error: CommandError): string {
  const detail = errorDetail(error);
  // The key comes from `errorDetail`, whose keys a test checks in both languages.
  const text = t(detail.key, { ...detail.values });
  return t("shell:errors.couldNot", { action: actionText(t, action), detail: text });
}
