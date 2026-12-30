// The export and import's texts that need no window (SSH-74, ADR-023): an item's name, what the
// preview says of it and how it went. What is exported, refused and written is the core's.
import type { TFunction } from "i18next";
import type { ImportOutcomeItem, ItemKindItem, ItemRef, PreviewStateItem } from "./bindings";

/** A text that tells items apart, for React's `key` and the replace choices. */
export function itemKey(item: ItemRef): string {
  return `${item.kind}\u0000${item.name}`;
}

/** The translation key of an item's line: "Server web", "Folder prod", "Network profile jump". */
export function itemLabelKey(kind: ItemKindItem): string {
  switch (kind) {
    case "server":
      return "transfer.itemServer";
    case "folder":
      return "transfer.itemFolder";
    case "profile":
      return "transfer.itemProfile";
    default: {
      const unknown: never = kind;
      return unknown;
    }
  }
}

export function previewText(t: TFunction<"shell">, state: PreviewStateItem): string {
  switch (state.kind) {
    case "new":
      return t("shell:transfer.new");
    case "exists":
      return t("shell:transfer.exists");
    case "refused":
      return t("shell:transfer.refused", { reason: state.reason });
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

export function outcomeText(t: TFunction<"shell">, outcome: ImportOutcomeItem): string {
  switch (outcome.kind) {
    case "imported":
      return t("shell:transfer.imported");
    case "replaced":
      return t("shell:transfer.replaced");
    case "skipped":
      return t("shell:transfer.skipped");
    case "refused":
      return t("shell:transfer.refused", { reason: outcome.reason });
    case "failed":
      return outcome.passwordsLeft.length > 0
        ? t("shell:transfer.failedLeaving", { reason: outcome.reason, entries: outcome.passwordsLeft.join(", ") })
        : t("shell:transfer.failed", { reason: outcome.reason });
    default: {
      const unknown: never = outcome;
      return unknown;
    }
  }
}
