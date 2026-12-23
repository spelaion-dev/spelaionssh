import { type ChangeEvent, type FormEvent, type RefObject, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type {
  AgentKindItem,
  CommandError,
  ConnectionItem_Serialize,
  ConnectionTree_Serialize,
  GeneratedKeyItem,
  KeyDefaultsItem,
  KeyDescriptionItem,
  KeyFileFormatItem,
  KeyFormatsItem,
  LoadedKeyItem,
  MadeKeyItem,
  PublicFormatItem,
} from "../bindings";
import { commands } from "../bindings";
import { errorDetail } from "../connections";
import { sayText } from "../sessionState";
import { environmentName } from "../environment";
import {
  agentName,
  CURVES,
  curveName,
  DEFAULT_CHOICE,
  DEFAULT_FORMATS,
  formatsProblem,
  installQuestions,
  installTargets,
  KEY_TYPES,
  type KeyChoice,
  formatsFor,
  HYBRID_AGENTS,
  keyFilesFor,
  keyFileStem,
  keyKindOf,
  keyTypeTexts,
  loadedActions,
  newPassphraseProblem,
  offersPpk,
  openSshPathFor,
  passphraseProblem,
  pathAfterTypeChange,
  ppkPathFor,
  publicPathFor,
  type Setting,
  settingOf,
  type Text,
  validVariableName,
} from "../keysPage";
import { Dialog, DialogGroup } from "./Dialog";
import { EditorSection } from "./Fields";
import { Icon } from "./Icons";
import { Segmented } from "./Segmented";

function useDetail() {
  const { t } = useTranslation("shell");
  return (error: CommandError) => {
    return sayText(t, errorDetail(error));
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
function Made({ made, onDone, showPublic }: { made: MadeKeyItem; onDone: (notice: string) => void; showPublic: boolean }) {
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
      {showPublic && (
        <div className="field">
          <label htmlFor={`${id}-public`}>{t("keys.publicLine")}</label>
          <textarea id={`${id}-public`} className="input input-code key-public" readOnly rows={3} value={made.publicLine} />
        </div>
      )}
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
        {showPublic && (
          <button type="button" className="button" onClick={() => void navigator.clipboard.writeText(made.publicLine)}>
            {t("keys.copyPublic")}
          </button>
        )}
        <button type="button" className="button button-primary" data-autofocus onClick={() => onDone(t("keys.done"))}>
          {t("keys.done")}
        </button>
      </div>
    </>
  );
}

/** "Browse…" beside a path: the system's dialog, to open a file or to write one. The path
 *  chosen goes into the field; nothing is done with it until the person confirms. */
function BrowseButton({ path, save, onChosen }: { path: string; save: boolean; onChosen: (path: string) => void }) {
  const { t } = useTranslation("shell");
  return (
    <button
      type="button"
      className="button"
      onClick={() =>
        void commands.browseKeyFile(path, save).then((result) => {
          if (result.status === "ok" && result.data !== null) onChosen(result.data);
        })
      }
    >
      {t("keys.browse")}
    </button>
  );
}

/** A path field with "Browse…" beside it. */
export function PathField({
  label,
  path,
  save,
  onChange,
  help,
  autoFocus = false,
}: {
  label: string;
  path: string;
  save: boolean;
  onChange: (path: string) => void;
  /** The help text under it. */
  help?: string;
  autoFocus?: boolean;
}) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <div className="field-row key-path-row">
        <input
          id={id}
          className="input input-code field-grow"
          data-autofocus={autoFocus ? true : undefined}
          spellCheck={false}
          aria-describedby={help === undefined ? undefined : `${id}-help`}
          value={path}
          onChange={(event) => onChange(event.target.value)}
        />
        <BrowseButton path={path} save={save} onChosen={onChange} />
      </div>
      {help !== undefined && (
        <p id={`${id}-help`} className="field-help">
          {help}
        </p>
      )}
    </div>
  );
}

/** The eye beside a passphrase: shows or hides what is typed in its fields. */
function EyeButton({ shown, onToggle }: { shown: boolean; onToggle: () => void }) {
  const { t } = useTranslation("shell");
  const label = shown ? t("keys.hidePassphrase") : t("keys.showPassphrase");
  return (
    <button type="button" className="icon-button" aria-pressed={shown} aria-label={label} title={label} onClick={onToggle}>
      <Icon name={shown ? "hide" : "show"} />
    </button>
  );
}

/** A number of the advanced settings, typed as text and checked when the dialog is sent. */
function NumberField({
  label,
  help,
  value,
  placeholder,
  problem,
  onChange,
}: {
  label: string;
  help: string;
  value: string;
  placeholder?: string;
  problem: Text | null;
  onChange: (value: string) => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        className="input input-number key-number"
        inputMode="numeric"
        value={value}
        placeholder={placeholder}
        aria-invalid={problem ? true : undefined}
        onChange={(event) => onChange(event.target.value)}
      />
      {problem ? (
        <p className="field-error">
          <Icon name="error" />
          {t(problem.key, { ...problem.values })}
        </p>
      ) : (
        <p className="field-help">{help}</p>
      )}
    </div>
  );
}

/** The generator's dialog: the form, then the key made. */
type Generating = { readonly kind: "form" } | { readonly kind: "made"; readonly made: GeneratedKeyItem };

/** "Generate a key…" (SSH-265): a key of the type and size chosen (Ed25519 by default; ECDSA
 *  P-256, P-384 or P-521; RSA 2048, 3072 or 4096), a comment (`user@host` proposed), a
 *  passphrase typed twice (none only once confirmed), the advanced settings of its derivation,
 *  where to write it and in which formats. Nothing existing is written over. The passphrase's
 *  fields are read when the dialog is sent and emptied: never in React state. */
export function GenerateKey({
  agentsFor,
  onLoad,
  onMade,
  onCancel,
  onDone,
}: {
  agentsFor: (path: string) => AgentKindItem[];
  onLoad: (path: string, agent: AgentKindItem) => void;
  onMade: () => void;
  onCancel: () => void;
  onDone: (notice: string) => void;
}) {
  const { t } = useTranslation("shell");
  const tr = (text: Text) => t(text.key, { ...text.values });
  const detail = useDetail();
  const id = useId();
  const [defaults, setDefaults] = useState<KeyDefaultsItem | null>(null);
  const [choice, setChoice] = useState<KeyChoice>(DEFAULT_CHOICE);
  const [comment, setComment] = useState<string | null>(null);
  const [path, setPath] = useState("");
  const proposed = useRef("");
  const first = useRef<HTMLInputElement>(null);
  const second = useRef<HTMLInputElement>(null);
  const [shown, setShown] = useState(false);
  const [empty, setEmpty] = useState(true);
  const [noneConfirmed, setNoneConfirmed] = useState(false);
  const [formats, setFormats] = useState<KeyFormatsItem>(DEFAULT_FORMATS);
  const [advanced, setAdvanced] = useState(false);
  const [rounds, setRounds] = useState("");
  const [memory, setMemory] = useState("");
  const [passes, setPasses] = useState("");
  const [lanes, setLanes] = useState("");
  const [tried, setTried] = useState(false);
  const [problem, setProblem] = useState<Text | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const [step, setStep] = useState<Generating>({ kind: "form" });

  useEffect(() => {
    void commands.keyGeneratorDefaults().then((result) => {
      if (result.status !== "ok") return;
      setDefaults(result.data);
      setComment((now) => now ?? result.data.comment);
      setRounds((now) => (now === "" ? String(result.data.bcryptRounds) : now));
      setMemory((now) => (now === "" ? String(result.data.argon2MemoryKib) : now));
      setLanes((now) => (now === "" ? String(result.data.argon2Parallelism) : now));
    });
  }, []);
  // The path proposed follows the type, unless the person wrote their own. The answer for a type
  // chosen before may come last: it is dropped (SSH-382).
  useEffect(() => {
    let dropped = false;
    void commands.suggestedKeyPath(keyFileStem(choice.type)).then((result) => {
      if (dropped || result.status !== "ok") return;
      // The proposal before this one, taken now: React runs the update later.
      const before = proposed.current;
      proposed.current = result.data;
      setPath((now) => pathAfterTypeChange(now, before, result.data));
    });
    return () => {
      dropped = true;
    };
  }, [choice.type]);

  const passphraseNow = (confirmed: boolean = noneConfirmed) =>
    newPassphraseProblem(first.current?.value ?? "", second.current?.value ?? "", confirmed);
  const onInput = () => {
    setEmpty((first.current?.value ?? "") === "" && (second.current?.value ?? "") === "");
    if (tried) setProblem(passphraseNow());
  };
  const roundsSetting = settingOf(rounds, 1, defaults?.maxBcryptRounds ?? 1, false);
  const lanesSetting = settingOf(lanes, 1, defaults?.maxArgon2Parallelism ?? 1, false);
  const lanesValue = lanesSetting.ok ? (lanesSetting.value ?? 1) : 1;
  const memorySetting = settingOf(memory, 8 * lanesValue, defaults?.maxArgon2MemoryKib ?? 1, false);
  const passesSetting = settingOf(passes, 1, defaults?.maxArgon2Passes ?? 1, true);
  const shownProblem = (setting: Setting) => (tried && !setting.ok ? setting.problem : null);
  // What is saved: a type that has no `.ppk` (a hybrid key) leaves it out, whatever was ticked.
  const saved = formatsFor(choice.type, formats);
  const formatsNow = formatsProblem(saved);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setTried(true);
    const found = passphraseNow();
    setProblem(found);
    if (defaults === null || path.trim() === "" || found !== null || formatsNow !== null) return;
    if (!roundsSetting.ok || !memorySetting.ok || !passesSetting.ok || !lanesSetting.ok) {
      setAdvanced(true);
      return;
    }
    const chosen = takeField(first);
    takeField(second);
    setEmpty(true);
    setSending(true);
    setFailure(null);
    const result = await commands.generateKeyFile(path, chosen === "" ? null : chosen, {
      kind: keyKindOf(choice),
      comment: comment ?? "",
      formats: saved,
      bcryptRounds: roundsSetting.value ?? defaults.bcryptRounds,
      argon2MemoryKib: memorySetting.value ?? defaults.argon2MemoryKib,
      argon2Passes: passesSetting.value,
      argon2Parallelism: lanesSetting.value ?? defaults.argon2Parallelism,
    });
    setSending(false);
    if (result.status === "ok") {
      setStep({ kind: "made", made: result.data });
      onMade();
    } else setFailure(t("keys.notChanged", { detail: detail(result.error) }));
  };

  if (step.kind === "made") {
    const made = step.made;
    return (
      <Dialog title={t("keys.generateTitle")} size="lg" onCancel={() => onDone(t("keys.generated", { file: made.path }))}>
        <p className="dialog-text">{t("keys.generatedFiles", { files: made.files.join(", ") })}</p>
        <KeyView path={made.path} description={made.description} agents={agentsFor(made.path)} onLoad={(agent) => onLoad(made.path, agent)} />
        <Made made={{ path: made.path, publicLine: made.description.publicLine }} onDone={onDone} showPublic={false} />
      </Dialog>
    );
  }

  const set = (key: keyof KeyFormatsItem) => (event: ChangeEvent<HTMLInputElement>) => setFormats({ ...formats, [key]: event.target.checked });
  return (
    <Dialog title={t("keys.generateTitle")} size="lg" onCancel={onCancel}>
      <form className="form" noValidate onSubmit={(event) => void submit(event)}>
        <DialogGroup>
          <div className="field" role="radiogroup" aria-labelledby={`${id}-type`}>
            <span className="field-label" id={`${id}-type`}>
              {t("keys.typeLabel")}
            </span>
            {KEY_TYPES.map((type) => {
              const texts = keyTypeTexts(type);
              return (
                <label key={type} className="check-field">
                  <input
                    type="radio"
                    className="checkbox"
                    name={`${id}-type`}
                    value={type}
                    checked={choice.type === type}
                    data-autofocus={choice.type === type ? true : undefined}
                    onChange={() => setChoice({ ...choice, type })}
                  />
                  <span className="check-text">
                    <span>{tr(texts.name)}</span>
                    <span className="field-help">{tr(texts.help)}</span>
                  </span>
                </label>
              );
            })}
          </div>
          {choice.type === "ecdsa" && (
            <div className="field">
              <span className="field-label">{t("keys.curveLabel")}</span>
              <Segmented
                label={t("keys.curveLabel")}
                value={choice.curve}
                options={CURVES.map((curve) => [curve, curveName(curve)] as const)}
                onChange={(curve) => setChoice({ ...choice, curve })}
              />
            </div>
          )}
          {choice.type === "rsa" && (
            <div className="field">
              <span className="field-label">{t("keys.bitsLabel")}</span>
              <Segmented
                label={t("keys.bitsLabel")}
                value={String(choice.bits)}
                options={(defaults?.rsaSizes ?? [choice.bits]).map((bits) => [String(bits), t("keys.bits", { bits: String(bits) })] as const)}
                onChange={(bits) => setChoice({ ...choice, bits: Number(bits) })}
              />
            </div>
          )}
        </DialogGroup>
        <DialogGroup>
          <div className="field">
            <label htmlFor={`${id}-comment`}>{t("keys.generateComment")}</label>
            <input id={`${id}-comment`} className="input" value={comment ?? ""} onChange={(event) => setComment(event.target.value)} />
          </div>
          <div className="field">
            <label htmlFor={`${id}-pass1`}>{t("keys.passphrase")}</label>
            <div className="field-row key-path-row">
              <input
                id={`${id}-pass1`}
                ref={first}
                className="input field-grow"
                type={shown ? "text" : "password"}
                autoComplete="new-password"
                spellCheck={false}
                onInput={onInput}
              />
              <EyeButton shown={shown} onToggle={() => setShown(!shown)} />
            </div>
          </div>
          <div className="field">
            <label htmlFor={`${id}-pass2`}>{t("keys.passphraseAgain")}</label>
            <input
              id={`${id}-pass2`}
              ref={second}
              className="input"
              type={shown ? "text" : "password"}
              autoComplete="new-password"
              spellCheck={false}
              aria-invalid={problem?.key === "keys.passphraseMismatch" ? true : undefined}
              onInput={onInput}
            />
            {problem?.key === "keys.passphraseMismatch" && (
              <p className="field-error">
                <Icon name="error" />
                {tr(problem)}
              </p>
            )}
          </div>
          {empty && (
            <div className="dialog-warning" role="alert">
              <Icon name="unencrypted" />
              <div className="check-text">
                <span>{t("keys.noPassphraseWarning")}</span>
                <label className="check-field">
                  <input
                    type="checkbox"
                    className="checkbox"
                    checked={noneConfirmed}
                    onChange={(event) => {
                      setNoneConfirmed(event.target.checked);
                      if (tried) setProblem(passphraseNow(event.target.checked));
                    }}
                  />
                  <span>{t("keys.noPassphraseConfirm")}</span>
                </label>
                {problem?.key === "keys.noPassphraseConfirmNeeded" && (
                  <p className="field-error">
                    <Icon name="error" />
                    {tr(problem)}
                  </p>
                )}
              </div>
            </div>
          )}
        </DialogGroup>
        <DialogGroup>
          <PathField label={t("keys.generatePath")} path={path} save onChange={setPath} />
          <div className="field">
            <span className="field-label">{t("keys.formatsLabel")}</span>
            <label className="check-field">
              <input type="checkbox" className="checkbox" checked={formats.openssh} onChange={set("openssh")} />
              <span>{t("keys.formatOpenSsh")}</span>
            </label>
            {offersPpk(choice.type) && (
              <label className="check-field">
                <input type="checkbox" className="checkbox" checked={formats.ppk} onChange={set("ppk")} />
                <span>{t("keys.formatPpk")}</span>
              </label>
            )}
            <label className="check-field">
              <input type="checkbox" className="checkbox" checked={formats.publicOpenssh} onChange={set("publicOpenssh")} />
              <span>{t("keys.formatPublicOpenSsh")}</span>
            </label>
            <label className="check-field">
              <input type="checkbox" className="checkbox" checked={formats.publicRfc4716} onChange={set("publicRfc4716")} />
              <span>{t("keys.formatPublicRfc4716")}</span>
            </label>
            {formatsNow ? (
              <p className="field-error">
                <Icon name="error" />
                {tr(formatsNow)}
              </p>
            ) : (
              <p className="field-help key-path">{t("keys.filesWritten", { files: keyFilesFor(path, saved).join(", ") })}</p>
            )}
          </div>
        </DialogGroup>
        <EditorSection title={t("keys.advanced")} open={advanced} onToggle={() => setAdvanced(!advanced)} closedNote={null}>
          <NumberField
            label={t("keys.bcryptRounds")}
            help={t("keys.bcryptRoundsHelp", { rounds: String(defaults?.bcryptRounds ?? "") })}
            value={rounds}
            problem={shownProblem(roundsSetting)}
            onChange={setRounds}
          />
          <NumberField
            label={t("keys.argon2Memory")}
            help={t("keys.argon2MemoryHelp", { memory: String(defaults?.argon2MemoryKib ?? "") })}
            value={memory}
            problem={shownProblem(memorySetting)}
            onChange={setMemory}
          />
          <NumberField
            label={t("keys.argon2Passes")}
            help={t("keys.argon2PassesHelp")}
            value={passes}
            placeholder={t("keys.argon2PassesAuto")}
            problem={shownProblem(passesSetting)}
            onChange={setPasses}
          />
          <NumberField
            label={t("keys.argon2Parallelism")}
            help={t("keys.argon2ParallelismHelp", { lanes: String(defaults?.argon2Parallelism ?? "") })}
            value={lanes}
            problem={shownProblem(lanesSetting)}
            onChange={setLanes}
          />
        </EditorSection>
        <Failure text={failure} />
        <div className="dialog-actions">
          <button type="button" className="button" onClick={onCancel}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary" disabled={sending || defaults === null}>
            {sending ? t("keys.generating") : t("keys.generateConfirm")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

/** A sub-dialog of a key's view. */
type ViewAction =
  | { readonly kind: "none" }
  | { readonly kind: "savePublic" }
  | { readonly kind: "install" }
  | { readonly kind: "comment" }
  | { readonly kind: "passphrase" }
  | { readonly kind: "saveAs"; readonly format: SaveFormat };

/** What a key is (SSH-265), for a key made or loaded: its type and size, its fingerprints
 *  (SHA-256, and MD5 for old servers), its randomart as `ssh-keygen` draws it, its comment and
 *  its public line to select; then Copy public key, Save public key as…, Load into the agent
 *  (once the page lists it) and Install on a server…. A loaded key also offers what its format
 *  allows (`loaded`). Nothing of a private key is in it. */
function KeyView({
  path,
  description,
  agents,
  onLoad,
  loaded,
  onChanged,
}: {
  path: string;
  description: KeyDescriptionItem;
  agents: readonly AgentKindItem[];
  onLoad: (agent: AgentKindItem) => void;
  loaded?: { readonly format: KeyFileFormatItem; readonly encrypted: boolean };
  onChanged?: (description: KeyDescriptionItem) => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [action, setAction] = useState<ViewAction>({ kind: "none" });
  const [notice, setNotice] = useState<string | null>(null);
  const close = (text: string) => {
    setAction({ kind: "none" });
    setNotice(text);
  };
  const none = () => setAction({ kind: "none" });
  const offers = loaded ? loadedActions(loaded.format, description.hybrid) : null;

  return (
    <>
      <div className="key-view">
        <div className="key-facts">
          <p className="key-type">{description.keyType}</p>
          <dl className="key-fingerprints">
            <dt>{t("keys.commentLabel")}</dt>
            <dd>{description.comment === "" ? t("keys.noComment") : description.comment}</dd>
            <dt>{t("keys.sha256Label")}</dt>
            <dd className="key-path">{description.sha256}</dd>
            <dt>{t("keys.md5Label")}</dt>
            <dd className="key-path">{description.md5}</dd>
          </dl>
        </div>
        <pre className="key-randomart" aria-label={t("keys.randomartLabel")}>
          {description.randomart}
        </pre>
      </div>
      {description.hybrid && <p className="field-help">{t(HYBRID_AGENTS.key)}</p>}
      <div className="field">
        <label htmlFor={`${id}-public`}>{t("keys.publicLine")}</label>
        <textarea id={`${id}-public`} className="input input-code key-public" readOnly rows={3} value={description.publicLine} />
      </div>
      <div className="key-actions">
        <button
          type="button"
          className="button"
          onClick={() => void navigator.clipboard.writeText(description.publicLine).then(() => setNotice(t("keys.copied", { file: path })))}
        >
          {t("keys.copyPublic")}
        </button>
        <button type="button" className="button" onClick={() => setAction({ kind: "savePublic" })}>
          {t("keys.savePublic")}
        </button>
        {agents.map((agent) => (
          <button key={agent} type="button" className="button" onClick={() => onLoad(agent)}>
            {t("keys.load", { agent: t(agentName(agent).key) })}
          </button>
        ))}
        <button type="button" className="button" onClick={() => setAction({ kind: "install" })}>
          {t("keys.install")}
        </button>
        {offers?.changeComment && (
          <button type="button" className="button" onClick={() => setAction({ kind: "comment" })}>
            {t("keys.changeComment")}
          </button>
        )}
        {offers?.changePassphrase && (
          <button type="button" className="button" onClick={() => setAction({ kind: "passphrase" })}>
            {t("keys.changePassphrase")}
          </button>
        )}
        {offers?.saveAsOpenSsh && (
          <button type="button" className="button" onClick={() => setAction({ kind: "saveAs", format: "openSsh" })}>
            {t("keys.saveAsOpenSsh")}
          </button>
        )}
        {offers?.saveAsPpk && (
          <button type="button" className="button" onClick={() => setAction({ kind: "saveAs", format: "ppk" })}>
            {t("keys.saveAsPpk")}
          </button>
        )}
      </div>
      {notice !== null && (
        <p className="field-help" role="status">
          {notice}
        </p>
      )}
      {action.kind === "savePublic" && <SavePublicKey path={path} line={description.publicLine} onCancel={none} onDone={close} />}
      {action.kind === "install" && <InstallKey path={path} onCancel={none} onDone={close} />}
      {action.kind === "comment" && loaded && (
        <ChangeComment
          path={path}
          comment={description.comment}
          encrypted={loaded.encrypted}
          onCancel={none}
          onDone={(changed, text) => {
            close(text);
            onChanged?.(changed);
          }}
        />
      )}
      {action.kind === "passphrase" && <ChangePassphrase path={path} onCancel={none} onDone={close} />}
      {action.kind === "saveAs" && <SaveAs path={path} format={action.format} onCancel={none} onDone={close} />}
    </>
  );
}

/** "Save public key as…": where, and in which format (an OpenSSH line or RFC 4716's). */
function SavePublicKey({ path, line, onCancel, onDone }: { path: string; line: string; onCancel: () => void; onDone: (notice: string) => void }) {
  const { t } = useTranslation("shell");
  const detail = useDetail();
  const [format, setFormat] = useState<PublicFormatItem>("openSsh");
  const [to, setTo] = useState(publicPathFor(path, "openSsh"));
  const [failure, setFailure] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const choose = (next: PublicFormatItem) => {
    if (to === publicPathFor(path, format)) setTo(publicPathFor(path, next));
    setFormat(next);
  };
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (to.trim() === "") return;
    setSending(true);
    const result = await commands.savePublicKeyAs(line, to, format);
    setSending(false);
    if (result.status === "ok") onDone(t("keys.publicSaved", { file: result.data }));
    else setFailure(t("keys.notChanged", { detail: detail(result.error) }));
  };
  return (
    <Dialog title={t("keys.savePublicTitle")} size="md" onCancel={onCancel}>
      <form className="form" noValidate onSubmit={(event) => void submit(event)}>
        <div className="field">
          <span className="field-label">{t("keys.publicFormatLabel")}</span>
          <Segmented
            label={t("keys.publicFormatLabel")}
            value={format}
            options={[
              ["openSsh", t("keys.publicFormatOpenSsh")],
              ["rfc4716", t("keys.publicFormatRfc4716")],
            ]}
            onChange={choose}
          />
        </div>
        <PathField label={t("keys.saveAsPath")} path={to} save onChange={setTo} autoFocus />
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
    </Dialog>
  );
}

/** "Change comment…": the new comment and, when the key has one, its passphrase. The file keeps
 *  its format and passphrase; it is replaced only once what was written reads back. */
function ChangeComment({
  path,
  comment,
  encrypted,
  onCancel,
  onDone,
}: {
  path: string;
  comment: string;
  encrypted: boolean;
  onCancel: () => void;
  onDone: (description: KeyDescriptionItem, notice: string) => void;
}) {
  const { t } = useTranslation("shell");
  const detail = useDetail();
  const id = useId();
  const [text, setText] = useState(comment);
  const passphrase = useRef<HTMLInputElement>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const typed = takeField(passphrase);
    setSending(true);
    const result = await commands.changeKeyComment(path, typed === "" ? null : typed, text);
    setSending(false);
    if (result.status === "ok") onDone(result.data, t("keys.commentChanged", { file: path }));
    else setFailure(t("keys.notChanged", { detail: detail(result.error) }));
  };
  return (
    <Dialog title={t("keys.changeCommentTitle")} size="sm" onCancel={onCancel}>
      <form className="form" noValidate onSubmit={(event) => void submit(event)}>
        <p className="dialog-text input-code">{path}</p>
        <div className="field">
          <label htmlFor={`${id}-comment`}>{t("keys.generateComment")}</label>
          <input id={`${id}-comment`} className="input" data-autofocus value={text} onChange={(event) => setText(event.target.value)} />
        </div>
        {encrypted && (
          <div className="field">
            <label htmlFor={`${id}-passphrase`}>{t("keys.currentPassphrase")}</label>
            <input id={`${id}-passphrase`} ref={passphrase} className="input" type="password" autoComplete="current-password" />
          </div>
        )}
        <Failure text={failure} />
        <div className="dialog-actions">
          <button type="button" className="button" onClick={onCancel}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary" disabled={sending}>
            {t("keys.changeCommentConfirm")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

/** "Load a key…"'s steps: the path, then its passphrase if it has one, then the key. */
type Loading = { readonly kind: "path"; readonly asking: boolean } | { readonly kind: "loaded"; readonly key: LoadedKeyItem };

/** "Load a key…" (SSH-265): an OpenSSH, PuTTY, PEM or PKCS#8 key, its passphrase asked when it
 *  has one, shown as a key made is (`KeyView`), with what its format allows: a new comment, a
 *  new passphrase, saved as OpenSSH or PuTTY, its public half saved in either format. */
export function LoadKeyFile({
  agentsFor,
  onLoad,
  onCancel,
  onDone,
}: {
  agentsFor: (path: string) => AgentKindItem[];
  onLoad: (path: string, agent: AgentKindItem) => void;
  onCancel: () => void;
  onDone: (notice: string) => void;
}) {
  const { t } = useTranslation("shell");
  const detail = useDetail();
  const id = useId();
  const [path, setPath] = useState("");
  const passphrase = useRef<HTMLInputElement>(null);
  const [step, setStep] = useState<Loading>({ kind: "path", asking: false });
  const [failure, setFailure] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (path.trim() === "") return;
    const typed = takeField(passphrase);
    setSending(true);
    setFailure(null);
    const result = await commands.loadKeyFile(path, typed === "" ? null : typed);
    setSending(false);
    if (result.status === "ok") setStep({ kind: "loaded", key: result.data });
    else if (needsPassphrase(result.error) && step.kind === "path" && !step.asking) setStep({ kind: "path", asking: true });
    else setFailure(t("keys.notChanged", { detail: detail(result.error) }));
  };
  if (step.kind === "loaded") {
    const key = step.key;
    const done = () => onDone(t("keys.loadFileDone", { file: key.path }));
    return (
      <Dialog title={t("keys.loadFileTitle")} size="lg" onCancel={done}>
        <p className="dialog-text input-code">{key.path}</p>
        <KeyView
          path={key.path}
          description={key.description}
          agents={agentsFor(key.path)}
          onLoad={(agent) => onLoad(key.path, agent)}
          loaded={{ format: key.format, encrypted: key.encrypted }}
          onChanged={(description) => setStep({ kind: "loaded", key: { ...key, description } })}
        />
        <div className="dialog-actions">
          <button type="button" className="button button-primary" data-autofocus onClick={done}>
            {t("keys.done")}
          </button>
        </div>
      </Dialog>
    );
  }
  return (
    <Dialog title={t("keys.loadFileTitle")} size="md" onCancel={onCancel}>
      <form className="form" noValidate onSubmit={(event) => void submit(event)}>
        <PathField label={t("keys.loadFilePath")} path={path} save={false} onChange={setPath} autoFocus />
        {step.kind === "path" && step.asking && (
          <div className="field">
            <label htmlFor={`${id}-passphrase`}>{t("keys.passphrase")}</label>
            <input id={`${id}-passphrase`} ref={passphrase} className="input" type="password" autoComplete="current-password" data-autofocus />
            <p className="field-help">{t("keys.loadFilePassphraseHelp")}</p>
          </div>
        )}
        <Failure text={failure} />
        <div className="dialog-actions">
          <button type="button" className="button" onClick={onCancel}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary" disabled={sending}>
            {t("keys.loadFileConfirm")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

/** Whether the core said the key needs its passphrase to open. */
function needsPassphrase(error: CommandError): boolean {
  return error.kind === "notSaved" && error.reason.kind === "keyPassphraseNeeded";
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

/** A private key's format to save as. */
type SaveFormat = "openSsh" | "ppk";

/** "Save as OpenSSH…" and "Save as PuTTY…": a key written in the other format, with the same
 *  passphrase; nothing existing is written over. */
export function SaveAs({
  path,
  format,
  onCancel,
  onDone,
}: {
  path: string;
  format: SaveFormat;
  onCancel: () => void;
  onDone: (notice: string) => void;
}) {
  const { t } = useTranslation("shell");
  const detail = useDetail();
  const id = useId();
  const [to, setTo] = useState(format === "ppk" ? ppkPathFor(path) : openSshPathFor(path));
  const passphrase = useRef<HTMLInputElement>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [made, setMade] = useState<MadeKeyItem | null>(null);
  const [sending, setSending] = useState(false);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (to.trim() === "") return;
    const typed = takeField(passphrase);
    setSending(true);
    const given = typed === "" ? null : typed;
    const result = format === "ppk" ? await commands.saveKeyAsPpk(path, given, to) : await commands.saveKeyAsOpenssh(path, given, to);
    setSending(false);
    if (result.status === "ok") setMade(result.data);
    else setFailure(t("keys.notChanged", { detail: detail(result.error) }));
  };
  const title = format === "ppk" ? t("keys.saveAsPpkTitle") : t("keys.saveAsTitle");
  return (
    <Dialog title={title} size="md" onCancel={onCancel}>
      {made ? (
        <>
          <p className="dialog-text">{t("keys.savedAs", { from: path, file: made.path })}</p>
          <Made made={made} onDone={onDone} showPublic />
        </>
      ) : (
        <form className="form" noValidate onSubmit={(event) => void submit(event)}>
          <p className="dialog-text input-code">{path}</p>
          <PathField label={t("keys.saveAsPath")} path={to} save onChange={setTo} autoFocus />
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
