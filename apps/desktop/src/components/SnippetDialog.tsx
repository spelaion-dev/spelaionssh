import type { TFunction } from "i18next";
import { useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type SnippetLineItem, type SnippetRefusal_Serialize as SnippetRefusal, type TeamSnippetRefusalItem_Serialize } from "../bindings";
import { chosenInOrder, labelsOf, stillChosen, type Target, targetsOf } from "../commandBar";
import { errorText } from "../errorText";
import { problemText } from "../problems";
import { snippetLineSaid } from "../reasons";
import { sayText } from "../sessionState";
import { type Destination, type Offered, offeredKey, refusedSnippetText, sessionsFor, sourceOf } from "../snippets";
import { Dialog } from "./Dialog";
import { Segmented } from "./Segmented";

/** What the preview shows: the line each session would get, or why none gets it. */
type Preview =
  | { readonly kind: "none" }
  | { readonly kind: "lines"; readonly lines: readonly SnippetLineItem[] }
  | { readonly kind: "refused"; readonly text: string };

/** What the dialog says after sending, when it stays open. */
type Status = { readonly kind: "none" } | { readonly kind: "said"; readonly text: string };

/** The text of a refusal, in the person's terms. */
export function refusalText(t: TFunction<"shell">, refusal: SnippetRefusal): string {
  switch (refusal.kind) {
    case "invalid":
      return t("snippets.invalid", { detail: sayText(t, snippetLineSaid(refusal.problem)) });
    case "controlCharacter":
      return t("snippets.controlCharacter", { session: refusal.session });
    case "noValue":
      return t("snippets.noValue", { session: refusal.session, variable: `\${server.${refusal.field}}` });
    case "noSession":
      return t("snippets.gone");
    case "refused":
      return refusedSnippetText(t, refusal.refused);
    case "team":
      return teamRefusalText(t, refusal.reason);
    default: {
      const unknown: never = refusal;
      return unknown;
    }
  }
}

/** Why a team folder's snippet may not be used now (ADR-031), as the configuration decided. */
function teamRefusalText(t: TFunction<"shell">, reason: TeamSnippetRefusalItem_Serialize): string {
  switch (reason.kind) {
    case "notFound":
      return t("snippets.teamGone");
    case "unreachable":
      return t("snippets.teamUnreachable", { folder: reason.folder });
    case "untrusted":
      return t("snippets.teamUntrusted", { folder: reason.folder });
    case "needsReview":
      return t("snippets.teamNeedsReview", { folder: reason.folder });
    case "doesNotLoad":
      return t("snippets.fileProblem", { detail: problemText(t, reason.problem) });
    default: {
      const unknown: never = reason;
      return unknown;
    }
  }
}

/** Sends a snippet (SSH-73, WORK-9), the person's own or a trusted team folder's (ADR-031), to
 *  the session in front, every member of its input group, or the sessions ticked, showing
 *  first the line each will get, its `${server.…}` replaced by that session's own values. The
 *  core makes the lines and sends them, as the command bar sends (never round a group); a
 *  production server is named and asked about before anything goes. A team snippet is sent by
 *  its key: the core reads the line that was reviewed. `sessions` changes whenever a session
 *  opens, closes or changes state. */
export function SnippetDialog({
  offered,
  front,
  sessions,
  onClose,
}: {
  offered: Offered;
  /** The session of the pane in front, if there is one. */
  front: number | null;
  sessions: string;
  onClose: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const snippet = offered.snippet;
  const source = sourceOf(offered);
  const sourceKey = `${offeredKey(offered)}\n${source.kind === "own" ? source.line : ""}`;
  const [targets, setTargets] = useState<readonly Target[]>([]);
  const [group, setGroup] = useState<readonly number[]>([]);
  const [destination, setDestination] = useState<Destination>(front === null ? "chosen" : "session");
  const [chosen, setChosen] = useState<ReadonlySet<number>>(new Set(front === null ? [] : [front]));
  const [preview, setPreview] = useState<Preview>({ kind: "none" });
  const [status, setStatus] = useState<Status>({ kind: "none" });
  const [asking, setAsking] = useState<readonly string[] | null>(null);

  useEffect(() => {
    void commands.listSessions().then((result) => {
      if (result.status !== "ok") return;
      const now = targetsOf(result.data);
      setTargets(now);
      setChosen((current) => stillChosen(current, now));
    });
    if (front !== null) {
      void commands.inputGroupOf(front).then((result) => {
        if (result.status === "ok") setGroup(result.data);
      });
    }
  }, [sessions, front]);

  const to = sessionsFor(destination, front, group, chosenInOrder(chosen, targets));
  const toKey = to.join(",");
  useEffect(() => {
    if (to.length === 0) {
      setPreview({ kind: "none" });
      return;
    }
    let gone = false;
    void commands.previewSnippet(to, source).then((result) => {
      if (gone) return;
      if (result.status === "error") {
        setPreview({ kind: "refused", text: errorText(t, "send", result.error) });
      } else if (result.data.kind === "lines") {
        setPreview({ kind: "lines", lines: result.data.lines });
      } else {
        setPreview({ kind: "refused", text: refusalText(t, result.data.refusal) });
      }
    });
    return () => {
      gone = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `to` and `source` are new each render: `toKey` and `sourceKey` are what matter
  }, [toKey, sourceKey, t]);

  const send = async (agreed: boolean) => {
    const result = await commands.sendSnippet(to, source, agreed);
    if (result.status === "error") {
      setStatus({ kind: "said", text: errorText(t, "send", result.error) });
      return;
    }
    const outcome = result.data;
    switch (outcome.kind) {
      case "refused":
        setStatus({ kind: "said", text: refusalText(t, outcome.refusal) });
        return;
      case "line": {
        const line = outcome.outcome;
        switch (line.kind) {
          case "sent":
            if (line.notConnected.length === 0) {
              onClose();
            } else {
              setStatus({
                kind: "said",
                text: t("commandBar.sentSkipped", {
                  sent: labelsOf(line.sent, targets).join(", ") || "—",
                  skipped: labelsOf(line.notConnected, targets).join(", "),
                }),
              });
            }
            return;
          case "mustAsk":
            setAsking(line.names);
            return;
          case "notOneLine":
            setStatus({ kind: "said", text: t("commandBar.notOneLine") });
            return;
          case "noSession":
            setStatus({ kind: "said", text: t("snippets.gone") });
            return;
          default: {
            const unknown: never = line;
            return unknown;
          }
        }
      }
      default: {
        const unknown: never = outcome;
        return unknown;
      }
    }
  };

  const options: (readonly [Destination, string])[] = [
    ...(front !== null ? [["session", t("snippets.toSession")] as const] : []),
    ...(group.length > 0 ? [["group", t("snippets.toGroup", { count: group.length })] as const] : []),
    ["chosen", t("snippets.toChosen")],
  ];
  const ready = to.length > 0 && preview.kind === "lines";

  return (
    <Dialog title={t("snippets.sendTitle", { name: snippet.name })} size="md" onCancel={onClose}>
      {offered.kind === "team" && <p className="field-help">{t("snippets.teamFrom", { folder: offered.snippet.folderName })}</p>}
      {snippet.description && <p className="dialog-text">{snippet.description}</p>}
      <div className="field">
        <Segmented label={t("snippets.sendTo")} value={destination} options={options} onChange={setDestination} />
      </div>
      {destination === "chosen" && (
        <div className="command-bar-targets" role="group" aria-label={t("snippets.sendTo")}>
          {targets.length === 0 && <span className="command-bar-none">{t("commandBar.noSessions")}</span>}
          {targets.map((target) => {
            const box = `${id}-${target.session}`;
            return (
              <span key={target.session} className="command-bar-target">
                <input
                  id={box}
                  type="checkbox"
                  className="checkbox"
                  checked={chosen.has(target.session)}
                  onChange={(event) =>
                    setChosen((current) => {
                      const next = new Set(current);
                      if (event.target.checked) next.add(target.session);
                      else next.delete(target.session);
                      return next;
                    })
                  }
                />
                <label htmlFor={box}>
                  {target.label}
                  {!target.connected && <span className="command-bar-state">{t("commandBar.notConnected")}</span>}
                </label>
              </span>
            );
          })}
        </div>
      )}
      <h4 className="snippet-preview-title" id={`${id}-preview`}>
        {t("snippets.preview")}
      </h4>
      {preview.kind === "none" && <p className="field-help">{t("snippets.noDestination")}</p>}
      {preview.kind === "refused" && (
        <p className="field-error" role="alert">
          {preview.text}
        </p>
      )}
      {preview.kind === "lines" && (
        <ul className="snippet-preview" aria-labelledby={`${id}-preview`}>
          {preview.lines.map((line) => (
            <li key={line.session} className="snippet-preview-item">
              <span className="snippet-preview-session">
                {labelsOf([line.session], targets)[0] ?? line.name}
                {!line.connected && <span className="command-bar-state">{t("snippets.skipped")}</span>}
              </span>
              <pre className="paste-preview snippet-preview-line">{line.line}</pre>
            </li>
          ))}
        </ul>
      )}
      {status.kind === "said" && (
        <p className="command-bar-status" role="status">
          {status.text}
        </p>
      )}
      <div className="dialog-actions">
        <button type="button" className="button" onClick={onClose}>
          {t("dialog.cancel")}
        </button>
        <button type="button" className="button button-primary" data-autofocus disabled={!ready} onClick={() => void send(false)}>
          {t("snippets.send")}
        </button>
      </div>
      {asking && (
        <Dialog title={t("commandBar.askTitle")} size="md" onCancel={() => setAsking(null)}>
          <p className="dialog-text">{t("commandBar.askBody", { names: asking.join(", ") })}</p>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setAsking(null)}>
              {t("dialog.cancel")}
            </button>
            <button
              type="button"
              className="button button-danger"
              onClick={() => {
                setAsking(null);
                void send(true);
              }}
            >
              {t("commandBar.askConfirm")}
            </button>
          </div>
        </Dialog>
      )}
    </Dialog>
  );
}
