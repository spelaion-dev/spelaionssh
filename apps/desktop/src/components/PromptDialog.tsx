import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { type FormEvent, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type AnswerItem, commands, events, type PromptItem } from "../bindings";
import { errorText } from "../errorText";
import { NO_PROMPTS, type PromptQueue, promptTexts, withEvent, withoutPrompt, withPending } from "../prompts";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** The questions the core asks this window while its sessions connect (ADR-007), one dialog at
 *  a time, oldest first. Only this window's: the core emits each question to the window that
 *  opened the session, and this listens to its own window alone. */
export function Prompts() {
  const [queue, setQueue] = useState<PromptQueue>(NO_PROMPTS);

  useEffect(() => {
    const listening = events.promptEvent(getCurrentWebviewWindow()).listen(({ payload }) => {
      setQueue((current) => withEvent(current, payload));
    });
    // A page that starts again (reloaded) still owes the core its answers.
    void commands.pendingPrompts().then((result) => {
      if (result.status === "ok") setQueue((current) => withPending(current, result.data));
    });
    return () => {
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  const first = queue[0];
  if (!first) return null;
  return (
    <PromptDialog
      key={first.id}
      prompt={first}
      onDone={() => setQueue((current) => withoutPrompt(current, first.id))}
    />
  );
}

/** One question. A secret is never in React's state: it is read from its field when the person
 *  answers, the field is emptied, and it goes to the core in the answer. Escape is Cancel. */
function PromptDialog({ prompt, onDone }: { prompt: PromptItem; onDone: () => void }) {
  const { t } = useTranslation("shell");
  const texts = promptTexts(prompt.connection, prompt.question);
  const field = useRef<HTMLInputElement>(null);
  const fieldId = useId();
  const [failure, setFailure] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  // Until the app closes is the default (SSH-134): the person types a key's passphrase once.
  const [keep, setKeep] = useState(true);
  const keepId = useId();
  // Remembering it in the keychain is asked each time, unticked (SpelaionDB's ADR-090).
  const [remember, setRemember] = useState(false);
  const rememberId = useId();

  const send = async (answer: AnswerItem) => {
    setSending(true);
    const result = await commands.answerPrompt(prompt.id, answer);
    setSending(false);
    // Answered, or no longer waiting (its session closed meanwhile): either way it is done.
    if (result.status === "ok" || result.error.kind === "promptGone") onDone();
    else setFailure(errorText(t, "answer", result.error));
  };

  const cancel = () => void send({ kind: "cancel" });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    switch (texts.takes.kind) {
      case "accept":
        void send({ kind: "accept" });
        break;
      case "secret": {
        const input = field.current;
        if (!input) return;
        const secret = input.value;
        input.value = "";
        if (texts.remember !== null && remember) void send({ kind: "secretToRemember", secret });
        else if (texts.keep !== null && keep) void send({ kind: "secretUntilClosed", secret });
        else void send({ kind: "secret", secret });
        break;
      }
      default: {
        const unknown: never = texts.takes;
        return unknown;
      }
    }
  };

  const accepting = texts.takes.kind === "accept";
  return (
    <Dialog title={t(texts.title.key, { ...texts.title.values })} size="md" onCancel={cancel}>
      <form className="form" onSubmit={submit}>
        <p className="dialog-text">{t(texts.body.key, { ...texts.body.values })}</p>
        {texts.detail && <p className="prompt-detail">{t(texts.detail.key, { ...texts.detail.values })}</p>}
        {texts.serverText !== null && <p className="prompt-server-text">{texts.serverText}</p>}
        {texts.retry && (
          <p className="field-error" role="alert">
            <Icon name="error" />
            {t(texts.retry.key, { ...texts.retry.values })}
          </p>
        )}
        {texts.field && texts.takes.kind === "secret" && (
          <div className="field">
            <label htmlFor={fieldId}>{t(texts.field.key, { ...texts.field.values })}</label>
            <input
              ref={field}
              id={fieldId}
              className="input"
              type={texts.takes.shown ? "text" : "password"}
              autoComplete="off"
              autoCapitalize="off"
              spellCheck={false}
              data-autofocus
            />
          </div>
        )}
        {texts.keep && (
          <div className="check-field">
            <input
              id={keepId}
              type="checkbox"
              className="checkbox"
              checked={keep}
              onChange={(event) => setKeep(event.target.checked)}
            />
            <div className="check-text">
              <label htmlFor={keepId}>{t(texts.keep.key, { ...texts.keep.values })}</label>
            </div>
          </div>
        )}
        {texts.remember && (
          <div className="check-field">
            <input
              id={rememberId}
              type="checkbox"
              className="checkbox"
              checked={remember}
              onChange={(event) => setRemember(event.target.checked)}
            />
            <div className="check-text">
              <label htmlFor={rememberId}>{t(texts.remember.key, { ...texts.remember.values })}</label>
            </div>
          </div>
        )}
        {failure !== null && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{failure}</span>
          </p>
        )}
        <div className="dialog-actions">
          {/* Trusting a key is the risky choice: Cancel has the focus. */}
          <button type="button" className="button" data-autofocus={accepting ? true : undefined} onClick={cancel}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary" disabled={sending}>
            {t(texts.action.key, { ...texts.action.values })}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
