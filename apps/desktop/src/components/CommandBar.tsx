import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "../bindings";
import { chosenInOrder, type HistoryPlace, historyStep, labelsOf, stillChosen, type Target, targetsOf } from "../commandBar";
import { errorText } from "../errorText";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** What the bar says under its line, where the line was sent from (no toasts). */
type Status =
  | { readonly kind: "none" }
  | { readonly kind: "sent"; readonly sent: readonly string[]; readonly skipped: readonly string[] }
  | { readonly kind: "notOneLine" }
  | { readonly kind: "gone" }
  | { readonly kind: "failed"; readonly text: string };

/** The command bar (SSH-44, WORK-5, ADR-009): one line, then Enter, sent to the sessions the
 *  person ticks, in this window or another, without joining them in a group. The core sends it
 *  and decides that a production server asks first: the bar then asks, naming each, and sends
 *  again only on a yes. ↑ and ↓ walk the lines sent before (the core's history, in memory);
 *  a line from the history is only put back in the field, never sent on its own. `sessions`
 *  changes whenever a session opens, closes or changes state, so the list follows. */
export function CommandBar({ sessions, onClose }: { sessions: string; onClose: () => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const field = useRef<HTMLInputElement>(null);
  const [targets, setTargets] = useState<readonly Target[]>([]);
  const [chosen, setChosen] = useState<ReadonlySet<number>>(new Set());
  const [line, setLine] = useState("");
  const [history, setHistory] = useState<readonly string[]>([]);
  const [place, setPlace] = useState<HistoryPlace>(null);
  /** What was being typed before walking the history, given back past its newest line. */
  const [typed, setTyped] = useState("");
  const [status, setStatus] = useState<Status>({ kind: "none" });
  const [asking, setAsking] = useState<{ readonly names: readonly string[]; readonly line: string; readonly to: readonly number[] } | null>(null);

  useEffect(() => {
    void commands.listSessions().then((result) => {
      if (result.status !== "ok") return;
      const now = targetsOf(result.data);
      setTargets(now);
      setChosen((current) => stillChosen(current, now));
    });
  }, [sessions]);
  const loadHistory = () =>
    void commands.commandHistory().then((result) => {
      if (result.status === "ok") setHistory(result.data);
    });
  useEffect(() => {
    loadHistory();
    field.current?.focus();
  }, []);

  const send = async (text: string, to: readonly number[], agreed: boolean) => {
    const result = await commands.sendLine([...to], text, agreed);
    if (result.status === "error") {
      setStatus({ kind: "failed", text: errorText(t, "send", result.error) });
      return;
    }
    const outcome = result.data;
    switch (outcome.kind) {
      case "sent":
        setStatus({ kind: "sent", sent: labelsOf(outcome.sent, targets), skipped: labelsOf(outcome.notConnected, targets) });
        setLine("");
        setTyped("");
        setPlace(null);
        loadHistory();
        return;
      case "mustAsk":
        setAsking({ names: outcome.names, line: text, to });
        return;
      case "notOneLine":
        setStatus({ kind: "notOneLine" });
        return;
      case "noSession":
        setStatus({ kind: "gone" });
        return;
      default: {
        const unknown: never = outcome;
        return unknown;
      }
    }
  };

  const to = chosenInOrder(chosen, targets);
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter") {
      event.preventDefault();
      if (to.length > 0) void send(line, to, false);
    } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      event.preventDefault();
      const next = historyStep(history, place, event.key === "ArrowUp" ? "up" : "down");
      if (place === null && next !== null) setTyped(line);
      setPlace(next);
      setLine(next === null ? typed : (history[next] ?? ""));
    } else if (event.key === "Escape") {
      event.preventDefault();
      onClose();
    }
  };

  const statusText = (): string | null => {
    switch (status.kind) {
      case "none":
        return null;
      case "sent":
        return status.skipped.length > 0
          ? t("commandBar.sentSkipped", { sent: status.sent.join(", ") || "—", skipped: status.skipped.join(", ") })
          : t("commandBar.sent", { sent: status.sent.join(", ") });
      case "notOneLine":
        return t("commandBar.notOneLine");
      case "gone":
        return t("commandBar.gone");
      case "failed":
        return status.text;
      default: {
        const unknown: never = status;
        return unknown;
      }
    }
  };
  const said = statusText();

  return (
    <section className="command-bar" aria-label={t("commandBar.label")}>
      <div className="command-bar-targets" role="group" aria-label={t("commandBar.sendTo")}>
        <span className="command-bar-heading">{t("commandBar.sendTo")}</span>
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
      <div className="command-bar-row">
        <input
          ref={field}
          className="input input-code command-bar-line"
          aria-label={t("commandBar.line")}
          placeholder={t("commandBar.placeholder")}
          autoComplete="off"
          spellCheck={false}
          value={line}
          onChange={(event) => {
            setLine(event.target.value);
            setPlace(null);
          }}
          onKeyDown={onKeyDown}
        />
        <button type="button" className="button button-primary" disabled={to.length === 0} onClick={() => void send(line, to, false)}>
          {t("commandBar.send")}
        </button>
        <button type="button" className="icon-button" aria-label={t("commandBar.close")} title={t("commandBar.close")} onClick={onClose}>
          <Icon name="close" />
        </button>
      </div>
      {said !== null && (
        <p className="command-bar-status" role="status">
          {said}
        </p>
      )}
      {asking && (
        <Dialog title={t("commandBar.askTitle")} size="md" onCancel={() => setAsking(null)}>
          <p className="dialog-text">{t("commandBar.askBody", { names: asking.names.join(", ") })}</p>
          <pre className="paste-preview" aria-label={t("commandBar.line")}>
            {asking.line}
          </pre>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setAsking(null)}>
              {t("dialog.cancel")}
            </button>
            <button
              type="button"
              className="button button-danger"
              onClick={() => {
                const { line: text, to: chosenNow } = asking;
                setAsking(null);
                void send(text, chosenNow, true);
              }}
            >
              {t("commandBar.askConfirm")}
            </button>
          </div>
        </Dialog>
      )}
    </section>
  );
}
