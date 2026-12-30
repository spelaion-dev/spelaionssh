import { type FormEvent, useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { problemText } from "../problems";
import type { ProfileItem_Serialize, ProfileSavedItem, ProxyKindItem } from "../bindings";
import { commands } from "../bindings";
import { movedStep } from "../connections";
import { errorText } from "../errorText";
import {
  type BeforeForm,
  defaultProxyPort,
  EMPTY_PROFILE,
  type HopForm,
  NEW_BEFORE,
  NEW_HOP,
  NEW_PROXY,
  type ProfileForm,
  type ProfileProblem,
  profileFieldsOf,
  profileFormOf,
  proxyHasPassword,
} from "../profiles";
import { CheckResults, useCheck } from "./CheckResults";
import { Dialog } from "./Dialog";
import { MethodList, SelectField, TextField } from "./Fields";
import { Icon } from "./Icons";

type View =
  | { readonly kind: "list" }
  | { readonly kind: "new" }
  | { readonly kind: "edit"; readonly name: string; readonly form: ProfileForm; readonly usedBy: readonly string[] };

type ListState =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly profiles: readonly ProfileItem_Serialize[] }
  | { readonly kind: "failed"; readonly message: string };

/** The personal network profiles (SSH-36, ROUTE-4): a list, and the editor of one. A profile
 *  is SpelaionDB's file, shared by both products: the configuration writes only its fields and
 *  keeps every line it does not change. */
export function ProfilesDialog({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation("shell");
  const [view, setView] = useState<View>({ kind: "list" });
  const [list, setList] = useState<ListState>({ kind: "loading" });
  const [notice, setNotice] = useState<string | null>(null);

  const reload = useCallback(async () => {
    const result = await commands.listProfiles();
    if (result.status === "ok") setList({ kind: "loaded", profiles: result.data });
    else setList({ kind: "failed", message: errorText(t, "readProfiles", result.error) });
  }, [t]);
  useEffect(() => {
    void reload();
  }, [reload]);

  const edit = async (profile: ProfileItem_Serialize) => {
    setNotice(null);
    const result = await commands.profileFields(profile.name);
    if (result.status === "ok") {
      setView({ kind: "edit", name: profile.name, form: profileFormOf(profile.name, result.data), usedBy: profile.usedBy });
    } else {
      setNotice(errorText(t, "readProfiles", result.error));
    }
  };
  const back = () => {
    setView({ kind: "list" });
    void reload();
  };
  /** What the keychain did not do of a profile's passwords, which was changed or deleted. */
  const sayLeft = ({ hopsAskedAgain, passwordsLeft }: ProfileSavedItem) => {
    const said = [
      ...(hopsAskedAgain.length > 0 ? [t("profiles.passwordsLost", { hops: hopsAskedAgain.join(", ") })] : []),
      ...(passwordsLeft.length > 0 ? [t("left.unusedPasswords", { entries: passwordsLeft.join(", ") })] : []),
    ];
    if (said.length > 0) setNotice(said.join(" "));
  };

  switch (view.kind) {
    case "new":
      return <ProfileEditor mode={{ kind: "new" }} initial={EMPTY_PROFILE} onLeft={sayLeft} onDone={back} />;
    case "edit":
      return <ProfileEditor mode={{ kind: "edit", name: view.name, usedBy: view.usedBy }} initial={view.form} onLeft={sayLeft} onDone={back} />;
    case "list":
      return (
        <Dialog title={t("profiles.title")} size="md" onCancel={onClose}>
          <p className="dialog-note">{t("profiles.intro")}</p>
          {list.kind === "loading" && <p className="dialog-note">{t("profiles.loading")}</p>}
          {list.kind === "failed" && (
            <p className="dialog-error" role="alert">
              <Icon name="error" />
              <span>{list.message}</span>
            </p>
          )}
          {list.kind === "loaded" && list.profiles.length === 0 && (
            <p className="dialog-note profiles-empty">{t("profiles.empty")}</p>
          )}
          {list.kind === "loaded" && list.profiles.length > 0 && (
            <ul className="profile-list" aria-label={t("profiles.title")}>
              {list.profiles.map((profile) => (
                <li key={profile.name} className="profile-row">
                  <div className="profile-text">
                    <span className="profile-name">{profile.name}</span>
                    <span className="profile-route">
                      {profile.problem !== null
                        ? t("profiles.broken", { detail: problemText(t, profile.problem) })
                        : [
                            ...(profile.before !== null ? [t("profiles.beforePart", { program: profile.before })] : []),
                            ...(profile.proxy ? [t("profiles.proxyPart", { address: profile.proxy })] : []),
                            ...profile.hops,
                          ].join(" → ")}
                    </span>
                    {profile.usedBy.length > 0 && (
                      <span className="profile-used">{t("profiles.usedBy", { count: profile.usedBy.length })}</span>
                    )}
                  </div>
                  <button
                    type="button"
                    className="button"
                    disabled={profile.problem !== null}
                    title={profile.problem !== null ? t("profiles.fixFirst") : undefined}
                    aria-label={t("profiles.editNamed", { name: profile.name })}
                    onClick={() => void edit(profile)}
                  >
                    {t("profiles.edit")}
                  </button>
                </li>
              ))}
            </ul>
          )}
          {notice !== null && (
            <p className="dialog-error" role="alert">
              <Icon name="error" />
              <span>{notice}</span>
            </p>
          )}
          <div className="dialog-actions">
            <button type="button" className="button dialog-actions-start" onClick={() => {
                setNotice(null);
                setView({ kind: "new" });
              }}
            >
              <Icon name="add" />
              {t("profiles.new")}
            </button>
            <button type="button" className="button button-primary" onClick={onClose}>
              {t("profiles.done")}
            </button>
          </div>
        </Dialog>
      );
    default: {
      const unknown: never = view;
      return unknown;
    }
  }
}

type EditorMode = { readonly kind: "new" } | { readonly kind: "edit"; readonly name: string; readonly usedBy: readonly string[] };

/** One profile: the program that runs first, its proxy, its hops in order (added, moved and
 *  removed), and its network options. "Test connection" saves first, then reaches each part in order. */
function ProfileEditor({
  mode,
  initial,
  onLeft,
  onDone,
}: {
  mode: EditorMode;
  initial: ProfileForm;
  onLeft: (saved: ProfileSavedItem) => void;
  onDone: () => void;
}) {
  const { t } = useTranslation("shell");
  const [form, setForm] = useState<ProfileForm>(initial);
  const [saved, setSaved] = useState<ProfileForm | null>(mode.kind === "edit" ? initial : null);
  const [problem, setProblem] = useState<ProfileProblem | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const check = useCheck();
  const id = useId();
  const field = (name: string) => `${id}-${name}`;
  const created = saved !== null;

  const change = (next: Partial<ProfileForm>) => {
    setForm((current) => ({ ...current, ...next }));
    setProblem(null);
  };
  const setBefore = (next: Partial<BeforeForm>) => form.before && change({ before: { ...form.before, ...next } });
  const setHop = (index: number, next: Partial<HopForm>) =>
    change({ hops: form.hops.map((hop, i) => (i === index ? { ...hop, ...next } : hop)) });

  const problemOf = (name: ProfileProblem["field"], hop?: number): string | null => {
    if (problem?.field !== name) return null;
    if ("hop" in problem && problem.hop !== hop) return null;
    switch (name) {
      case "name":
        return t("profiles.nameInvalid");
      case "connectTimeout":
        return t("editor.timeoutInvalid");
      case "keepaliveInterval":
        return t("editor.keepaliveIntervalInvalid");
      case "keepaliveCount":
        return t("editor.keepaliveCountInvalid");
      case "beforeProgram":
        return t("tools.programRequired");
      case "beforeTimeout":
        return t("profiles.beforeTimeoutInvalid");
      case "proxyHost":
      case "hopHost":
        return t("connectionDialog.hostRequired");
      case "proxyPort":
      case "hopPort":
        return t("profiles.portInvalid");
      case "hopUser":
        return t("profiles.userRequired");
      case "hopAuth":
        return t("profiles.authRequired");
      case "hops":
        return t("profiles.hopsRequired");
      default: {
        const unknown: never = name;
        return unknown;
      }
    }
  };

  useEffect(() => {
    if (!problem) return;
    const target = "hop" in problem ? `${problem.field}-${problem.hop}` : problem.field;
    document.getElementById(field(target))?.focus();
  });

  const save = async (): Promise<string | null> => {
    const checked = profileFieldsOf(form);
    if ("problem" in checked) {
      setProblem(checked.problem);
      return null;
    }
    setSaving(true);
    setFailure(null);
    const result = await commands.saveProfile(checked.ok.name, checked.ok.fields, !created);
    setSaving(false);
    if (result.status === "error") {
      setFailure(errorText(t, "saveProfile", result.error));
      return null;
    }
    onLeft(result.data);
    setSaved(form);
    return checked.ok.name;
  };
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (saving) return;
    if (await save()) onDone();
  };
  const test = async () => {
    if (saving || check.state.kind === "running") return;
    let name: string | null = form.name.trim();
    if (!created || form !== saved) name = await save();
    if (name === null) return;
    const target = name;
    await check.start(() => commands.testProfile(target));
  };
  const remove = async () => {
    const result = await commands.deleteProfile(form.name.trim());
    setConfirmDelete(false);
    if (result.status === "ok") {
      onLeft({ hopsAskedAgain: [], passwordsLeft: result.data });
      onDone();
    } else setFailure(errorText(t, "deleteProfile", result.error));
  };

  const proxyKinds: { value: ProxyKindItem; label: string }[] = [
    { value: "socks5", label: "SOCKS5" },
    { value: "socks4", label: "SOCKS4" },
    { value: "http", label: "HTTP CONNECT" },
  ];

  if (confirmDelete) {
    return (
      <Dialog title={t("profiles.deleteTitle")} size="sm" onCancel={() => setConfirmDelete(false)}>
        <p className="dialog-text">{t("profiles.deleteBody", { name: form.name.trim() })}</p>
        <div className="dialog-actions">
          <button type="button" className="button" data-autofocus onClick={() => setConfirmDelete(false)}>
            {t("dialog.cancel")}
          </button>
          <button type="button" className="button button-danger" onClick={() => void remove()}>
            {t("profiles.deleteConfirm")}
          </button>
        </div>
      </Dialog>
    );
  }

  return (
    <Dialog title={created ? t("profiles.editTitle", { name: form.name.trim() }) : t("profiles.newTitle")} size="lg" onCancel={onDone}>
      <form className="form editor" noValidate onSubmit={(event) => void submit(event)}>
        <p className="dialog-note">{t("profiles.shared")}</p>
        <TextField
          id={field("name")}
          label={t("profiles.name")}
          value={form.name}
          onChange={(value) => change({ name: value })}
          help={created ? t("profiles.nameFixed") : t("profiles.nameHelp")}
          error={problemOf("name")}
          disabled={created}
          autoFocus={!created}
          code
        />
        {mode.kind === "edit" && mode.usedBy.length > 0 && (
          <p className="field-help">{t("profiles.usedByList", { servers: mode.usedBy.join(", ") })}</p>
        )}

        <section className="editor-group" aria-labelledby={field("before-title")}>
          <h3 id={field("before-title")} className="editor-group-title">
            {t("profiles.before")}
          </h3>
          <label className="check-field">
            <input
              type="checkbox"
              className="checkbox"
              checked={form.before !== null}
              onChange={(event) => change({ before: event.target.checked ? NEW_BEFORE : null })}
            />
            <span>{t("profiles.runBefore")}</span>
          </label>
          {form.before !== null && (
            <>
              <p className="field-help">{t("profiles.beforeHelp")}</p>
              <div className="field-row">
                <TextField
                  className="field field-grow"
                  id={field("beforeProgram")}
                  label={t("tools.program")}
                  value={form.before.program}
                  onChange={(program) => setBefore({ program })}
                  help={t("tools.programHelp")}
                  error={problemOf("beforeProgram")}
                  code
                />
                <TextField
                  className="field field-port"
                  id={field("beforeTimeout")}
                  label={t("tools.timeLimit")}
                  value={form.before.timeout}
                  placeholder="30"
                  onChange={(timeout) => setBefore({ timeout })}
                  error={problemOf("beforeTimeout")}
                  numeric
                />
              </div>
              <TextField
                id={field("beforeArgs")}
                label={t("tools.args")}
                value={form.before.args}
                onChange={(args) => setBefore({ args })}
                help={t("profiles.beforeArgsHelp")}
                lines={3}
                code
              />
            </>
          )}
        </section>

        <section className="editor-group" aria-labelledby={field("proxy-title")}>
          <h3 id={field("proxy-title")} className="editor-group-title">
            {t("profiles.proxy")}
          </h3>
          <label className="check-field">
            <input
              type="checkbox"
              className="checkbox"
              checked={form.proxy !== null}
              onChange={(event) => change({ proxy: event.target.checked ? NEW_PROXY : null })}
            />
            <span>{t("profiles.throughProxy")}</span>
          </label>
          {form.proxy !== null && (
            <>
              <div className="field-row">
                <div className="field-grow">
                  <SelectField
                    id={field("proxyKind")}
                    label={t("profiles.proxyKind")}
                    value={form.proxy.kind}
                    options={proxyKinds}
                    onChange={(kind) => form.proxy && change({ proxy: { ...form.proxy, kind } })}
                  />
                </div>
                <TextField
                  className="field field-grow"
                  id={field("proxyHost")}
                  label={t("connectionDialog.host")}
                  value={form.proxy.host}
                  onChange={(host) => form.proxy && change({ proxy: { ...form.proxy, host } })}
                  error={problemOf("proxyHost")}
                  code
                />
                <TextField
                  className="field field-port"
                  id={field("proxyPort")}
                  label={t("connectionDialog.port")}
                  value={form.proxy.port}
                  placeholder={String(defaultProxyPort(form.proxy.kind))}
                  onChange={(port) => form.proxy && change({ proxy: { ...form.proxy, port } })}
                  error={problemOf("proxyPort")}
                  numeric
                  code
                />
              </div>
              <div className="field-row">
                <TextField
                  className="field field-grow"
                  id={field("proxyUser")}
                  label={proxyHasPassword(form.proxy.kind) ? t("profiles.proxyUser") : t("profiles.proxyUserId")}
                  value={form.proxy.user}
                  onChange={(user) => form.proxy && change({ proxy: { ...form.proxy, user } })}
                  help={t("profiles.optional")}
                  code
                />
                {proxyHasPassword(form.proxy.kind) && (
                  <TextField
                    className="field field-grow"
                    id={field("proxyPassword")}
                    label={t("editor.password")}
                    value={form.proxy.password}
                    onChange={(password) => form.proxy && change({ proxy: { ...form.proxy, password } })}
                    help={t("editor.passwordHelp")}
                    code
                  />
                )}
              </div>
            </>
          )}
        </section>

        <section className="editor-group" aria-labelledby={field("hops-title")}>
          <h3 id={field("hops-title")} className="editor-group-title">
            {t("profiles.hops")}
          </h3>
          <p className="field-help">{t("profiles.hopsHelp")}</p>
          {problemOf("hops") && (
            <p className="field-error">
              <Icon name="error" />
              {problemOf("hops")}
            </p>
          )}
          <ol className="hop-list">
            {form.hops.map((hop, index) => (
              // A hop has no identity but its place in the route.
              <li key={index} className="hop">
                <div className="hop-header">
                  <span className="hop-title">{t("profiles.hop", { number: index + 1 })}</span>
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={t("editor.moveUp", { item: t("profiles.hop", { number: index + 1 }) })}
                    title={t("editor.moveUp", { item: t("profiles.hop", { number: index + 1 }) })}
                    disabled={index === 0}
                    onClick={() => change({ hops: movedStep(form.hops, index, -1) })}
                  >
                    <Icon name="moveUp" />
                  </button>
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={t("editor.moveDown", { item: t("profiles.hop", { number: index + 1 }) })}
                    title={t("editor.moveDown", { item: t("profiles.hop", { number: index + 1 }) })}
                    disabled={index === form.hops.length - 1}
                    onClick={() => change({ hops: movedStep(form.hops, index, 1) })}
                  >
                    <Icon name="moveDown" />
                  </button>
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={t("profiles.removeHop", { number: index + 1 })}
                    title={t("profiles.removeHop", { number: index + 1 })}
                    onClick={() => change({ hops: form.hops.filter((_, i) => i !== index) })}
                  >
                    <Icon name="remove" />
                  </button>
                </div>
                <div className="field-row">
                  <TextField
                    className="field field-grow"
                    id={field(`hopHost-${index}`)}
                    label={t("connectionDialog.host")}
                    value={hop.host}
                    onChange={(host) => setHop(index, { host })}
                    error={problemOf("hopHost", index)}
                    code
                  />
                  <TextField
                    className="field field-port"
                    id={field(`hopPort-${index}`)}
                    label={t("connectionDialog.port")}
                    value={hop.port}
                    placeholder="22"
                    onChange={(port) => setHop(index, { port })}
                    error={problemOf("hopPort", index)}
                    numeric
                    code
                  />
                </div>
                <TextField
                  id={field(`hopUser-${index}`)}
                  label={t("connectionDialog.user")}
                  value={hop.user}
                  onChange={(user) => setHop(index, { user })}
                  error={problemOf("hopUser", index)}
                  code
                />
                <MethodList
                  label={t("editor.authOrder")}
                  steps={hop.auth}
                  onChange={(auth) => setHop(index, { auth })}
                  error={problemOf("hopAuth", index)}
                />
                <div className="field-row">
                  <TextField
                    className="field field-grow"
                    id={field(`hopKey-${index}`)}
                    label={t("connectionDialog.identityFile")}
                    value={hop.identityFile}
                    onChange={(identityFile) => setHop(index, { identityFile })}
                    help={t("profiles.optional")}
                    code
                  />
                  <TextField
                    className="field field-grow"
                    id={field(`hopPassword-${index}`)}
                    label={t("editor.password")}
                    value={hop.password}
                    onChange={(password) => setHop(index, { password })}
                    help={t("editor.passwordHelp")}
                    code
                  />
                </div>
                {index === 0 && (
                  <TextField
                    id={field("hopCommand-0")}
                    label={t("profiles.command")}
                    value={hop.command}
                    onChange={(command) => setHop(index, { command })}
                    help={form.proxy !== null ? t("profiles.commandNoProxy") : t("profiles.commandHelp")}
                    code
                  />
                )}
              </li>
            ))}
          </ol>
          <div>
            <button type="button" className="button" onClick={() => change({ hops: [...form.hops, NEW_HOP] })}>
              <Icon name="add" />
              {t("profiles.addHop")}
            </button>
          </div>
        </section>

        <section className="editor-group" aria-labelledby={field("network-title")}>
          <h3 id={field("network-title")} className="editor-group-title">
            {t("profiles.network")}
          </h3>
          <div className="field-row">
            <TextField
              className="field field-grow"
              id={field("connectTimeout")}
              label={t("editor.connectTimeout")}
              value={form.connectTimeout}
              placeholder="15"
              onChange={(connectTimeout) => change({ connectTimeout })}
              error={problemOf("connectTimeout")}
              numeric
            />
            <TextField
              className="field field-grow"
              id={field("keepaliveInterval")}
              label={t("editor.keepaliveInterval")}
              value={form.keepaliveInterval}
              placeholder="15"
              onChange={(keepaliveInterval) => change({ keepaliveInterval })}
              error={problemOf("keepaliveInterval")}
              numeric
            />
            <TextField
              className="field field-grow"
              id={field("keepaliveCount")}
              label={t("editor.keepaliveCount")}
              value={form.keepaliveCount}
              placeholder="3"
              onChange={(keepaliveCount) => change({ keepaliveCount })}
              error={problemOf("keepaliveCount")}
              numeric
            />
          </div>
          <p className="field-help">{t("profiles.networkHelp")}</p>
        </section>

        <CheckResults state={check.state} onCancel={check.cancel} />
        {failure !== null && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{failure}</span>
          </p>
        )}
        <div className="dialog-actions">
          {created && (
            <button type="button" className="button dialog-actions-start" onClick={() => setConfirmDelete(true)}>
              {t("profiles.delete")}
            </button>
          )}
          <button
            type="button"
            className={created ? "button" : "button dialog-actions-start"}
            disabled={saving || check.state.kind === "running"}
            onClick={() => void test()}
            title={!created || form !== saved ? t("check.savesFirst") : undefined}
          >
            {t("check.test")}
          </button>
          <button type="button" className="button" onClick={onDone}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary" disabled={saving}>
            {created ? t("profiles.save") : t("profiles.create")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
