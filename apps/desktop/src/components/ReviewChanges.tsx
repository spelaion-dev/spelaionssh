import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "../bindings";
import { errorText } from "../errorText";
import { clearedAtPaths } from "../left";
import { sayText, type StateText } from "../sessionState";
import { fieldName, type ItemState, itemState, type ReviewItem } from "../teams";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

function stateText(t: (key: string) => string, state: ItemState): string {
  switch (state) {
    case "new":
      return t("review.new");
    case "gone":
      return t("review.gone");
    case "changed":
      return t("review.changed");
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

type ReviewState =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly items: readonly ReviewItem[] }
  | { readonly kind: "failed"; readonly message: string };

/** "Review changes" (TEAM-6, ADR-014): every item of a trusted team folder that is not as it
 *  was when trusted, field by field, before and after as written, each accepted on its own or
 *  all together. What is accepted is sent back exactly as shown: if the files changed again
 *  meanwhile, the configuration accepts nothing and the review is read again. A change that
 *  turns on a field weakening the connection (`legacy_algorithms`, ADR-019) carries a mark,
 *  as the configuration says, never from a list here. A new server or cluster at whose path
 *  agents still have access says so, since accepting it removes that (ADR-040). */
export function ReviewChanges({
  root,
  name,
  onClose,
}: {
  root: string;
  name: string;
  /** Closed; `accepted` when something was accepted, so the tree is read again. */
  onClose: (accepted: boolean) => void;
}) {
  const { t } = useTranslation("shell");
  const [state, setState] = useState<ReviewState>({ kind: "loading" });
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [accepted, setAccepted] = useState(false);
  // What was removed from the paths of the new items just accepted (ADR-040).
  const [cleared, setCleared] = useState<readonly StateText[]>([]);

  const load = useCallback(async () => {
    const result = await commands.teamFolderReview(root);
    if (result.status === "ok") setState({ kind: "loaded", items: result.data });
    else setState({ kind: "failed", message: errorText(t, "review", result.error) });
  }, [root, t]);
  useEffect(() => {
    void load();
  }, [load]);

  const accept = async (items: readonly ReviewItem[]) => {
    setBusy(true);
    setNotice(null);
    setCleared([]);
    const result = await commands.acceptTeamChanges(root, [...items]);
    setBusy(false);
    if (result.status === "ok") {
      setAccepted(true);
      setCleared(clearedAtPaths(result.data));
    } else setNotice(errorText(t, "accept", result.error));
    // Read again either way: what is left, or what changed meanwhile.
    await load();
  };

  const items = state.kind === "loaded" ? state.items : [];
  return (
    <Dialog title={t("review.title", { name })} size="lg" closeLabel={t("dialog.close")} onCancel={() => onClose(accepted)}>
      <div className="review-body">
        <p className="dialog-text">{t("review.intro")}</p>
        {state.kind === "loading" && <p className="dialog-text">{t("review.loading")}</p>}
        {state.kind === "failed" && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{state.message}</span>
          </p>
        )}
        {notice !== null && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{notice}</span>
          </p>
        )}
        {cleared.length > 0 && (
          <p className="dialog-text" role="status">
            {cleared.map((line) => sayText(t, line)).join(" ")}
          </p>
        )}
        {state.kind === "loaded" && items.length === 0 && <p className="dialog-text">{t("review.nothing")}</p>}
        {items.map((item) => (
          <section key={item.file} className="review-item" aria-label={item.file}>
            <div className="review-item-header">
              <h3 className="review-file">{item.file}</h3>
              <span className="badge tone-neutral">{stateText(t, itemState(item))}</span>
              <button type="button" className="button" disabled={busy} onClick={() => void accept([item])}>
                {t("review.accept")}
              </button>
            </div>
            {item.removesAgentAccess && <p className="dialog-note">{t("review.removesAccess")}</p>}
            <table className="review-table">
              <thead>
                <tr>
                  <th scope="col">{t("review.field")}</th>
                  <th scope="col">{t("review.before")}</th>
                  <th scope="col">{t("review.after")}</th>
                </tr>
              </thead>
              <tbody>
                {item.changes.map((change) => (
                  <tr key={change.field}>
                    <td>
                      {fieldName(item, change) || t("review.wholeFile")}
                      {change.weakensConnection && (
                        <span className="badge tone-amber review-mark" title={t("review.weakensDetail")}>
                          {t("review.weakens")}
                        </span>
                      )}
                    </td>
                    <td>{change.before ?? t("review.absent")}</td>
                    <td>{change.after ?? t("review.absent")}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </section>
        ))}
      </div>
      <div className="dialog-actions review-actions">
        <button type="button" className="button" onClick={() => onClose(accepted)}>
          {t("dialog.close")}
        </button>
        <button
          type="button"
          className="button button-primary"
          disabled={busy || items.length === 0}
          onClick={() => void accept(items)}
        >
          {t("review.acceptAll", { count: items.length })}
        </button>
      </div>
    </Dialog>
  );
}
