// "Could not <action>: <detail>" (docs/ui-guidelines.md, "Errors"), for a command's error.
import type { TFunction } from "i18next";
import type { CommandError } from "./bindings";
import { errorDetail } from "./connections";
import { sayText } from "./sessionState";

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
  | "readKnownHosts"
  | "removeKnownHost"
  | "trustAuthority"
  | "saveLog"
  | "saveScheme"
  | "deleteScheme"
  | "readSettings"
  | "saveSettings"
  | "openFolder"
  | "closeFolder"
  | "trust"
  | "pin"
  | "unpin"
  | "joinGroup"
  | "review"
  | "accept"
  | "saveValues"
  | "readValues"
  | "forgetValue"
  | "readOnly"
  | "export"
  | "import"
  | "checkUpdate"
  | "installUpdate"
  | "startXServer"
  | "readAgents"
  | "saveAgents"
  | "readAudit"
  | "openFiles"
  | "listFiles"
  | "findPath"
  | "changeFiles"
  | "changeTransfer"
  | "download"
  | "upload"
  | "edit"
  | "changeForward"
  | "startForwards"
  | "startTool"
  | "changeTool"
  | "readTools"
  | "saveTools"
  | "send"
  | "readSnippets"
  | "saveSnippet"
  | "deleteSnippet"
  | "exportSnippets"
  | "importSnippets"
  | "run"
  | "saveRun"
  | "readCluster"
  | "saveCluster"
  | "openCluster";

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
    case "readKnownHosts":
      return t("shell:errors.actions.readKnownHosts");
    case "removeKnownHost":
      return t("shell:errors.actions.removeKnownHost");
    case "trustAuthority":
      return t("shell:errors.actions.trustAuthority");
    case "saveLog":
      return t("shell:errors.actions.saveLog");
    case "saveScheme":
      return t("shell:errors.actions.saveScheme");
    case "deleteScheme":
      return t("shell:errors.actions.deleteScheme");
    case "readSettings":
      return t("shell:errors.actions.readSettings");
    case "saveSettings":
      return t("shell:errors.actions.saveSettings");
    case "openFolder":
      return t("shell:errors.actions.openFolder");
    case "closeFolder":
      return t("shell:errors.actions.closeFolder");
    case "trust":
      return t("shell:errors.actions.trust");
    case "review":
      return t("shell:errors.actions.review");
    case "accept":
      return t("shell:errors.actions.accept");
    case "saveValues":
      return t("shell:errors.actions.saveValues");
    case "readValues":
      return t("shell:errors.actions.readValues");
    case "forgetValue":
      return t("shell:errors.actions.forgetValue");
    case "readOnly":
      return t("shell:errors.actions.readOnly");
    case "export":
      return t("shell:errors.actions.export");
    case "import":
      return t("shell:errors.actions.import");
    case "checkUpdate":
      return t("shell:errors.actions.checkUpdate");
    case "installUpdate":
      return t("shell:errors.actions.installUpdate");
    case "startXServer":
      return t("shell:errors.actions.startXServer");
    case "readAgents":
      return t("shell:errors.actions.readAgents");
    case "saveAgents":
      return t("shell:errors.actions.saveAgents");
    case "readAudit":
      return t("shell:errors.actions.readAudit");
    case "openFiles":
      return t("shell:errors.actions.openFiles");
    case "listFiles":
      return t("shell:errors.actions.listFiles");
    case "findPath":
      return t("shell:errors.actions.findPath");
    case "changeFiles":
      return t("shell:errors.actions.changeFiles");
    case "changeTransfer":
      return t("shell:errors.actions.changeTransfer");
    case "changeForward":
      return t("shell:errors.actions.changeForward");
    case "startForwards":
      return t("shell:errors.actions.startForwards");
    case "startTool":
      return t("shell:errors.actions.startTool");
    case "changeTool":
      return t("shell:errors.actions.changeTool");
    case "readTools":
      return t("shell:errors.actions.readTools");
    case "saveTools":
      return t("shell:errors.actions.saveTools")
    case "send":
      return t("shell:errors.actions.send");
    case "readSnippets":
      return t("shell:errors.actions.readSnippets");
    case "saveSnippet":
      return t("shell:errors.actions.saveSnippet");
    case "deleteSnippet":
      return t("shell:errors.actions.deleteSnippet");
    case "exportSnippets":
      return t("shell:errors.actions.exportSnippets");
    case "importSnippets":
      return t("shell:errors.actions.importSnippets");
    case "run":
      return t("shell:errors.actions.run");
    case "saveRun":
      return t("shell:errors.actions.saveRun");
    case "download":
      return t("shell:errors.actions.download");
    case "upload":
      return t("shell:errors.actions.upload");
    case "edit":
      return t("shell:errors.actions.edit");
    case "pin":
      return t("shell:errors.actions.pin");
    case "unpin":
      return t("shell:errors.actions.unpin");
    case "joinGroup":
      return t("shell:errors.actions.joinGroup");
    case "readCluster":
      return t("shell:errors.actions.readCluster");
    case "saveCluster":
      return t("shell:errors.actions.saveCluster");
    case "openCluster":
      return t("shell:errors.actions.openCluster");
    default: {
      const unknown: never = action;
      return unknown;
    }
  }
}

export function errorText(t: TFunction<"shell">, action: Action, error: CommandError): string {
  // The keys come from `errorDetail`, whose keys a test checks in both languages.
  const text = sayText(t, errorDetail(error));
  return t("shell:errors.couldNot", { action: actionText(t, action), detail: text });
}
