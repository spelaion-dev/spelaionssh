import type { TFunction } from "i18next";
import { useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type SnippetLineItem, type SnippetRefusal } from "../bindings";
import { chosenInOrder, labelsOf, stillChosen, type Target, targetsOf } from "../commandBar";
import { errorText } from "../errorText";
import { type Destination, type Snippet, sessionsFor, valueRefusalText } from "../snippets";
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
      return t("snippets.invalid", { detail: refusal.detail });
    case "noValue":
      return t("snippets.noValue", { session: refusal.session, variable: `\${server.${refusal.field}}` });
    case "noSession":
      return t("snippets.gone");
    default: {
      const unknown: never = refusal;
      return unknown;
    }
  }
}

/** Sends a snippet (SSH-73, WORK-9) to the session in front, every member of its input group,
 *  or the sessions ticked, showing first the line each will get, its `${server.…}` replaced
 *  by that session's own values. The core makes the lines and sends them, as the command bar
 *  sends (never round a group); a production server is named and asked about before anything
 *  goes. `sessions` changes whenever a session opens, closes or changes state. */
export function SnippetDialog({
  snippet,
  front,
  sessions,
  onClose,
}: {
  snippet: Snippet;
  /** The session of the pane in front, if there is one. */
  front: number | null;
  sessions: string;
  onClose: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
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
    void commands.previewSnippet(to, snippet.line).then((result) => {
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
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `to` is new each render: its ids, `toKey`, are what matter
  }, [toKey, snippet.line, t]);

  const send = async (agreed: boolean) => {
    const result = await commands.sendSnippet(to, snippet.line, agreed);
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
        const refused = outcome.refused.map((one) =>
          valueRefusalText(t, labelsOf([one.session], targets)[0] ?? one.name, one.field, one.reason),
        );
        switch (line.kind) {
          case "sent":
            if (line.notConnected.length === 0 && refused.length === 0) {
              onClose();
            } else {
              const skipped =
                line.notConnected.length === 0
                  ? []
                  : [
                      t("commandBar.sentSkipped", {
                        sent: labelsOf(line.sent, targets).join(", ") || "—",
                        skipped: labelsOf(line.notConnected, targets).join(", "),
                      }),
                    ];
              setStatus({ kind: "said", text: [...skipped, ...refused].join(" ") });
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
  const ready = to.length > 0 && preview.kind === "lines" && preview.lines.some((line) => line.gets.kind === "line");

  return (
    <Dialog title={t("snippets.sendTitle", { name: snippet.name })} size="md" onCancel={onClose}>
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
          {preview.lines.map((line) => {
            const label = labelsOf([line.session], targets)[0] ?? line.name;
            return (
              <li key={line.session} className="snippet-preview-item">
                <span className="snippet-preview-session">
                  {label}
                  {!line.connected && <span className="command-bar-state">{t("snippets.skipped")}</span>}
                </span>
                {line.gets.kind === "line" ? (
                  <pre className="paste-preview snippet-preview-line">{line.gets.line}</pre>
                ) : (
                  <p className="field-error" data-refused>
                    {valueRefusalText(t, label, line.gets.field, line.gets.reason)}
                  </p>
                )}
              </li>
            );
          })}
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
