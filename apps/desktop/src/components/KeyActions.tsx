import { type FormEvent, type RefObject, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { CommandError, ConnectionItem_Serialize, ConnectionTree_Serialize, MadeKeyItem } from "../bindings";
import { commands } from "../bindings";
import { errorDetail } from "../connections";
import { environmentName } from "../environment";
import { installQuestions, installTargets, openSshPathFor, passphraseProblem, type Text, validVariableName } from "../keysPage";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

function useDetail() {
  const { t } = useTranslation("shell");
  return (error: CommandError) => {
    const detail = errorDetail(error);
    return t(detail.key, { ...detail.values });
  };
}

function Failure({ text }: { text: string | null }) {
  if (text === null) return null;
  return (
    <p className="dialog-error" role="alert">
      <Icon name="error" />
      <span>{text}</span>
    </p>
  );
}

/** A passphrase field's text, read when the dialog is submitted, then the field emptied: a
 *  passphrase never enters React state (`docs/agent-map/desktop-and-terminal.md`). */
function takeField(field: RefObject<HTMLInputElement | null>): string {
  const input = field.current;
  if (input === null) return "";
  const value = input.value;
  input.value = "";
  return value;
}

/** The two fields of a new passphrase: read together, and emptied together. */
function usePassphraseFields() {
  const first = useRef<HTMLInputElement>(null);
  const second = useRef<HTMLInputElement>(null);
  return {
    first,
    second,
    /** Whether they are filled and match, from the fields, without keeping their text. */
    problem: (none: boolean) => passphraseProblem(first.current?.value ?? "", second.current?.value ?? "", none),
    /** The passphrase, and both fields emptied. */
    take: () => {
      const value = takeField(first);
      takeField(second);
      return value;
    },
  };
}

/** A new passphrase, twice, or none, with what having none means. The fields are not
 *  controlled: their text is read when the dialog is submitted. */
function NewPassphrase({
  fields,
  none,
  onNone,
  onInput,
  problem,
}: {
  fields: ReturnType<typeof usePassphraseFields>;
  none: boolean;
  onNone: (value: boolean) => void;
  onInput: () => void;
  problem: Text | null;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  return (
    <>
      <label className="check-field">
        <input type="checkbox" className="checkbox" checked={none} onChange={(event) => onNone(event.target.checked)} />
        <span className="check-text">
          <span>{t("keys.noPassphrase")}</span>
          <span className="field-help">{t("keys.noPassphraseHelp")}</span>
        </span>
      </label>
      {!none && (
        <>
          <div className="field">
            <label htmlFor={`${id}-1`}>{t("keys.passphrase")}</label>
            <input id={`${id}-1`} ref={fields.first} className="input" type="password" autoComplete="new-password" onInput={onInput} />
          </div>
          <div className="field">
            <label htmlFor={`${id}-2`}>{t("keys.passphraseAgain")}</label>
            <input
              id={`${id}-2`}
              ref={fields.second}
              className="input"
              type="password"
              autoComplete="new-password"
              aria-invalid={problem ? true : undefined}
              onInput={onInput}
            />
            {problem && (
              <p className="field-error">
                <Icon name="error" />
                {t(problem.key, { ...problem.values })}
              </p>
            )}
          </div>
        </>
      )}
    </>
  );
}

/** What a made key ends with: its public line to copy, and, optionally, its path kept as one of
 *  the person's variables (`user.toml`), so a team folder's servers that name it use it. */
function Made({ made, onDone }: { made: MadeKeyItem; onDone: (notice: string) => void }) {
  const { t } = useTranslation("shell");
  const detail = useDetail();
  const id = useId();
  const [variable, setVariable] = useState("");
  const [failure, setFailure] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);
  const save = async (event: FormEvent) => {
    event.preventDefault();
    const name = variable.trim();
    if (!validVariableName(name)) {
      setFailure(t("keys.variableInvalid"));
      return;
    }
    const result = await commands.setVariable(name, made.path);
    if (result.status === "ok") {
      setSaved(t("keys.variableSaved", { name, file: made.path }));
      setFailure(null);
    } else setFailure(t("keys.notChanged", { detail: detail(result.error) }));
  };
  return (
    <>
      <div className="field">
        <label htmlFor={`${id}-public`}>{t("keys.publicLine")}</label>
        <textarea id={`${id}-public`} className="input input-code key-public" readOnly rows={3} value={made.publicLine} />
      </div>
      <form className="field" onSubmit={(event) => void save(event)}>
        <label htmlFor={`${id}-variable`}>{t("keys.variable")}</label>
        <div className="field-row">
          <input
            id={`${id}-variable`}
            className="input input-code field-grow"
            value={variable}
            spellCheck={false}
            placeholder={t("keys.variablePlaceholder")}
            onChange={(event) => setVariable(event.target.value)}
          />
          <button type="submit" className="button" disabled={variable.trim() === ""}>
            {t("keys.variableSave")}
          </button>
        </div>
        <p className="field-help">{saved ?? t("keys.variableHelp", { file: made.path })}</p>
      </form>
      <Failure text={failure} />
      <div className="dialog-actions">
        <button type="button" className="button" onClick={() => void navigator.clipboard.writeText(made.publicLine)}>
          {t("keys.copyPublic")}
        </button>
        <button type="button" className="button button-primary" data-autofocus onClick={() => onDone(t("keys.done"))}>
          {t("keys.done")}
        </button>
      </div>
    </>
  );
}

/** "Generate a key…": an Ed25519 key, where (the person's `.ssh` by default), with a
 *  passphrase typed twice or none, and a comment. Nothing existing is written over. */
export function GenerateKey({ onCancel, onDone }: { onCancel: () => void; onDone: (notice: string) => void }) {
  const { t } = useTranslation("shell");
  const detail = useDetail();
  const id = useId();
  const [path, setPath] = useState("");
  const [comment, setComment] = useState("");
  const passphrase = usePassphraseFields();
  const [none, setNone] = useState(false);
  const [problem, setProblem] = useState<Text | null>(null);
  const [tried, setTried] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [made, setMade] = useState<MadeKeyItem | null>(null);
  const [sending, setSending] = useState(false);
  useEffect(() => {
    void commands.suggestedKeyPath().then((result) => {
      if (result.status === "ok") setPath((now) => (now === "" ? result.data : now));
    });
  }, []);
  const recheck = (noneNow: boolean = none) => {
    if (tried) setProblem(passphrase.problem(noneNow));
  };
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setTried(true);
    const found = passphrase.problem(none);
    setProblem(found);
    if (path.trim() === "" || found !== null) return;
    const chosen = passphrase.take();
    setSending(true);
    const result = await commands.generateKeyFile(path, none ? null : chosen, comment);
    setSending(false);
    if (result.status === "ok") setMade(result.data);
    else setFailure(t("keys.notChanged", { detail: detail(result.error) }));
  };
  return (
    <Dialog title={t("keys.generateTitle")} size="md" onCancel={onCancel}>
      {made ? (
        <>
          <p className="dialog-text">{t("keys.generated", { file: made.path })}</p>
          <Made made={made} onDone={onDone} />
        </>
      ) : (
        <form className="form" noValidate onSubmit={(event) => void submit(event)}>
          <div className="field">
            <label htmlFor={`${id}-path`}>{t("keys.generatePath")}</label>
            <input id={`${id}-path`} className="input input-code" data-autofocus spellCheck={false} value={path} onChange={(event) => setPath(event.target.value)} />
          </div>
          <div className="field">
            <label htmlFor={`${id}-comment`}>{t("keys.generateComment")}</label>
            <input id={`${id}-comment`} className="input" value={comment} placeholder={t("keys.generateCommentPlaceholder")} onChange={(event) => setComment(event.target.value)} />
          </div>
          <NewPassphrase
            fields={passphrase}
            none={none}
            onNone={(value) => {
              setNone(value);
              recheck(value);
            }}
            onInput={() => recheck()}
            problem={problem}
          />
          <Failure text={failure} />
          <div className="dialog-actions">
            <button type="button" className="button" onClick={onCancel}>
              {t("dialog.cancel")}
            </button>
            <button type="submit" className="button button-primary" disabled={sending}>
              {t("keys.generateConfirm")}
            </button>
          </div>
        </form>
      )}
    </Dialog>
  );
}

/** "Change passphrase…": the current one (empty when it has none), then the new one twice, or
 *  none. The file is replaced only once the new one reads back. */
export function ChangePassphrase({ path, onCancel, onDone }: { path: string; onCancel: () => void; onDone: (notice: string) => void }) {
  const { t } = useTranslation("shell");
  const detail = useDetail();
  const id = useId();
  const current = useRef<HTMLInputElement>(null);
  const passphrase = usePassphraseFields();
  const [none, setNone] = useState(false);
  const [problem, setProblem] = useState<Text | null>(null);
  const [tried, setTried] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const recheck = (noneNow: boolean = none) => {
    if (tried) setProblem(passphrase.problem(noneNow));
  };
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setTried(true);
    const found = passphrase.problem(none);
    setProblem(found);
    if (found !== null) return;
    const old = takeField(current);
    const chosen = passphrase.take();
    setSending(true);
    const result = await commands.changeKeyPassphrase(path, old === "" ? null : old, none ? null : chosen);
    setSending(false);
    if (result.status === "ok") onDone(t("keys.changed", { file: path }));
    else setFailure(t("keys.notChanged", { detail: detail(result.error) }));
  };
  return (
    <Dialog title={t("keys.changeTitle")} size="sm" onCancel={onCancel}>
      <form className="form" noValidate onSubmit={(event) => void submit(event)}>
        <p className="dialog-text input-code">{path}</p>
        <div className="field">
          <label htmlFor={`${id}-current`}>{t("keys.currentPassphrase")}</label>
          <input id={`${id}-current`} ref={current} className="input" type="password" autoComplete="current-password" data-autofocus />
          <p className="field-help">{t("keys.currentPassphraseHelp")}</p>
        </div>
        <NewPassphrase
          fields={passphrase}
          none={none}
          onNone={(value) => {
            setNone(value);
            recheck(value);
          }}
          onInput={() => recheck()}
          problem={problem}
        />
        <Failure text={failure} />
        <div className="dialog-actions">
          <button type="button" className="button" onClick={onCancel}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary" disabled={sending}>
            {t("keys.changeConfirm")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

/** "Save as OpenSSH…": a `.ppk` key written as an OpenSSH file, with the same passphrase. */
export function SaveAsOpenSsh({ path, onCancel, onDone }: { path: string; onCancel: () => void; onDone: (notice: string) => void }) {
  const { t } = useTranslation("shell");
  const detail = useDetail();
  const id = useId();
  const [to, setTo] = useState(openSshPathFor(path));
  const passphrase = useRef<HTMLInputElement>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [made, setMade] = useState<MadeKeyItem | null>(null);
  const [sending, setSending] = useState(false);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (to.trim() === "") return;
    const typed = takeField(passphrase);
    setSending(true);
    const result = await commands.saveKeyAsOpenssh(path, typed === "" ? null : typed, to);
    setSending(false);
    if (result.status === "ok") setMade(result.data);
    else setFailure(t("keys.notChanged", { detail: detail(result.error) }));
  };
  return (
    <Dialog title={t("keys.saveAsTitle")} size="md" onCancel={onCancel}>
      {made ? (
        <>
          <p className="dialog-text">{t("keys.savedAs", { from: path, file: made.path })}</p>
          <Made made={made} onDone={onDone} />
        </>
      ) : (
        <form className="form" noValidate onSubmit={(event) => void submit(event)}>
          <p className="dialog-text input-code">{path}</p>
          <div className="field">
            <label htmlFor={`${id}-to`}>{t("keys.saveAsPath")}</label>
            <input id={`${id}-to`} className="input input-code" data-autofocus spellCheck={false} value={to} onChange={(event) => setTo(event.target.value)} />
          </div>
          <div className="field">
            <label htmlFor={`${id}-passphrase`}>{t("keys.currentPassphrase")}</label>
            <input id={`${id}-passphrase`} ref={passphrase} className="input" type="password" autoComplete="current-password" />
            <p className="field-help">{t("keys.currentPassphraseHelp")}</p>
          </div>
          <Failure text={failure} />
          <div className="dialog-actions">
            <button type="button" className="button" onClick={onCancel}>
              {t("dialog.cancel")}
            </button>
            <button type="submit" className="button button-primary" disabled={sending}>
              {t("keys.saveAsConfirm")}
            </button>
          </div>
        </form>
      )}
    </Dialog>
  );
}

type InstallStep =
  | { readonly kind: "choose" }
  | { readonly kind: "ask"; readonly server: ConnectionItem_Serialize; readonly question: number }
  | { readonly kind: "installing"; readonly server: ConnectionItem_Serialize };

/** "Install on a server…": the person picks an SSH server, then the window asks, naming the
 *  server and the account; a guarded environment asks a second time (ADR-017). The server's own
 *  questions (its host key, a password) come as a session's would. Cancel has the focus. */
export function InstallKey({ path, onCancel, onDone }: { path: string; onCancel: () => void; onDone: (notice: string) => void }) {
  const { t, i18n } = useTranslation("shell");
  const detail = useDetail();
  const id = useId();
  const [tree, setTree] = useState<ConnectionTree_Serialize | null>(null);
  const [picked, setPicked] = useState("");
  const [step, setStep] = useState<InstallStep>({ kind: "choose" });
  const [failure, setFailure] = useState<string | null>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    void commands.listConnections().then((result) => {
      if (result.status === "ok") setTree(result.data);
      else setFailure(t("keys.notChanged", { detail: detail(result.error) }));
    });
    // Listed once, when the dialog opens.
  }, []);
  const servers = useMemo(() => (tree === null ? null : installTargets(tree, i18n.language)), [tree, i18n.language]);
  const first = servers?.[0];
  const chosen = picked !== "" ? picked : first ? keyOf(first) : "";
  // Each question gives the focus back to Cancel, the safe answer.
  useEffect(() => {
    if (step.kind === "ask") cancel.current?.focus();
  }, [step]);
  const install = async (server: ConnectionItem_Serialize) => {
    setStep({ kind: "installing", server });
    setFailure(null);
    const result = await commands.installKeyOnServer(path, server.key);
    const name = server.listing.kind === "server" ? server.listing.name : server.key.id;
    if (result.status === "ok") onDone(t(result.data ? "keys.installed" : "keys.installedAlready", { file: path, server: name }));
    else if (result.error.kind === "promptCancelled") setStep({ kind: "choose" });
    else {
      setFailure(t("keys.notChanged", { detail: detail(result.error) }));
      setStep({ kind: "choose" });
    }
  };
  const next = () => {
    switch (step.kind) {
      case "choose": {
        const server = servers?.find((item) => keyOf(item) === chosen);
        if (server) setStep({ kind: "ask", server, question: 0 });
        return;
      }
      case "ask": {
        const questions = installQuestions(path, step.server, (name) => environmentName(t, name));
        if (step.question + 1 < questions.length) setStep({ ...step, question: step.question + 1 });
        else void install(step.server);
        return;
      }
      case "installing":
        return;
      default: {
        const unknown: never = step;
        return unknown;
      }
    }
  };
  const question = step.kind === "ask" ? installQuestions(path, step.server, (name) => environmentName(t, name))[step.question] : null;
  const guarded = step.kind === "ask" && step.question > 0;
  return (
    <Dialog title={t("keys.installTitle")} size="md" onCancel={onCancel}>
      {step.kind === "choose" && (
        <div className="field">
          <label htmlFor={`${id}-server`}>{t("keys.installServer")}</label>
          {servers !== null && servers.length === 0 ? (
            <p className="field-help">{t("keys.installNoServers")}</p>
          ) : (
            <select id={`${id}-server`} className="input" data-autofocus value={chosen} onChange={(event) => setPicked(event.target.value)}>
              {(servers ?? []).map((item) => (
                <option key={keyOf(item)} value={keyOf(item)}>
                  {item.listing.kind === "server" ? `${item.listing.name} (${item.listing.host})` : item.key.id}
                </option>
              ))}
            </select>
          )}
        </div>
      )}
      {question && (
        <p className={guarded ? "dialog-warning" : "dialog-text"} role={guarded ? "alert" : undefined}>
          {guarded && <Icon name="unencrypted" />}
          <span>{t(question.key, { ...question.values })}</span>
        </p>
      )}
      {step.kind === "installing" && <p className="dialog-text">{t("keys.installing")}</p>}
      <Failure text={failure} />
      <div className="dialog-actions">
        <button ref={cancel} type="button" className="button" onClick={onCancel}>
          {t("dialog.cancel")}
        </button>
        <button
          type="button"
          className={guarded ? "button button-danger" : "button button-primary"}
          disabled={step.kind === "installing" || (step.kind === "choose" && !servers?.length)}
          onClick={next}
        >
          {step.kind === "choose" ? t("keys.installNext") : guarded ? t("keys.installGuardedConfirm") : t("keys.installConfirm")}
        </button>
      </div>
    </Dialog>
  );
}

function keyOf(item: ConnectionItem_Serialize): string {
  return JSON.stringify([item.key.folder, item.key.id]);
}
