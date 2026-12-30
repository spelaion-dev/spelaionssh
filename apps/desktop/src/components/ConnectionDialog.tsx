import { type FormEvent, useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ClearedItem, ConnectionKeyItem_Serialize, HighlightRuleItem, InheritedItem, SchemeItem, ToolDefinitionItem } from "../bindings";
import { commands } from "../bindings";
import {
  type AuthChoice,
  defaultPort,
  type EnvRow,
  type Form,
  type FormProblem,
  fieldsOf,
  type ForwardRow,
  type KnockRow,
  type Section,
  SECTIONS,
  sectionOf,
  sectionsFor,
  type Switch,
  type ToolRow,
  type TunnelChoice,
  keyText,
} from "../connections";
import { setupText, takesWebPage, toolName } from "../tools";
import { errorText } from "../errorText";
import type { Place } from "../teams";
import type { Folder } from "../tree";
import { CheckResults, useCheck } from "./CheckResults";
import { Dialog } from "./Dialog";
import { MethodList, SelectField, TextField } from "./Fields";
import { HighlightField } from "./HighlightField";
import { Icon } from "./Icons";
import { ProfilesDialog } from "./ProfilesDialog";
import { rovingTarget } from "../roving";

/** What the editor does: add a connection, or edit one, starting from its own values. */
export type ConnectionDialogMode =
  | { readonly kind: "add"; readonly places: readonly Place[] }
  | { readonly kind: "edit"; readonly key: ConnectionKeyItem_Serialize }
  /** A read-only team folder's server: its values shown, nothing to change (SSH-88). */
  | { readonly kind: "view"; readonly key: ConnectionKeyItem_Serialize }
  /** A folder's own defaults (CONN-2, CONN-6): what its servers take when they say nothing
   *  themselves. The same fields, but those only a server has: its name, host and certificate,
   *  and the connection test. */
  | { readonly kind: "folder"; readonly folder: Folder; readonly onSaved: () => void };

/** The server editor (SSH-36, CONN-1, ROUTE-5): its fields in sections, as WinSSHTerm's
 *  connection panel has them, each section a tab under the header (SSH-269): General,
 *  Authentication, Route, Terminal, Session, Files, Forwards and Tools, as the protocol has
 *  them. A value a folder above gives is shown as such, with the file it comes from; a section
 *  where the server says nothing of its own says so at the top of its tab. It opens on General,
 *  keeps its size while the tabs change, and a save problem shows its field's tab.
 *  "Test connection" saves first, then
 *  reaches each part of the route in order. The configuration writes the file and says what is
 *  wrong with it; the form only asks for a host, and numbers that are numbers.
 *
 *  `onChanged` is told when the file was saved and the editor stays open (to test it);
 *  `onSaved` when it was saved and the editor closes; `onCleared` before either, when a new
 *  connection was saved, what was removed from its path first (ADR-040);
 *  `onPasswordsLeft` then too, where the keychain may still have the password of what it was. */
export function ConnectionDialog({
  mode,
  initial,
  said,
  onCancel,
  onSaved,
  onChanged,
  onCleared,
  onPasswordsLeft,
}: {
  mode: ConnectionDialogMode;
  initial: Form;
  /** The sections the server's own file says something in: the others' tabs say that their
   *  values are inherited or the defaults. */
  said: ReadonlySet<Section>;
  onCancel: () => void;
  onSaved: (key: ConnectionKeyItem_Serialize) => void;
  onChanged: (key: ConnectionKeyItem_Serialize) => void;
  onCleared: (cleared: readonly ClearedItem[]) => void;
  onPasswordsLeft: (entries: readonly string[]) => void;
}) {
  const { t, i18n } = useTranslation("shell");
  const [form, setForm] = useState<Form>(initial);
  const [saved, setSaved] = useState<Form>(initial);
  const [key, setKey] = useState<ConnectionKeyItem_Serialize | null>(mode.kind === "add" || mode.kind === "folder" ? null : mode.key);
  const folder = mode.kind === "folder" ? mode.folder : null;
  const viewing = mode.kind === "view";
  const places = mode.kind === "add" ? mode.places : [];
  // Where a new connection is saved: the first place, the personal folder.
  const [team, setTeam] = useState<string | null>(places[0]?.team ?? null);
  const [problem, setProblem] = useState<FormProblem | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  // The tab shown: General when the editor opens (SSH-269).
  const [tab, setTab] = useState<Section>("general");
  const [inherited, setInherited] = useState<readonly InheritedItem[]>([]);
  const [profiles, setProfiles] = useState<readonly string[]>([]);
  const [editingProfiles, setEditingProfiles] = useState(false);
  const [schemes, setSchemes] = useState<readonly SchemeItem[]>([]);
  // When it was added from an agent's proposal (ADR-035 §8), until the person clears the mark.
  const [addedFromProposal, setAddedFromProposal] = useState<number | null>(null);
  const [markFailure, setMarkFailure] = useState<string | null>(null);
  const markedKey = mode.kind === "add" || mode.kind === "folder" ? null : keyText(mode.key);
  useEffect(() => {
    if (markedKey === null) return;
    void commands.proposalMarks().then((result) => {
      if (result.status !== "ok") return;
      const mark = result.data.find((each) => keyText(each.key) === markedKey);
      setAddedFromProposal(mark === undefined ? null : (mark.addedAtMs ?? 0));
    });
  }, [markedKey]);
  const clearMark = async () => {
    if (mode.kind === "add" || mode.kind === "folder") return;
    const result = await commands.clearProposalMark(mode.key);
    if (result.status === "ok") {
      setAddedFromProposal(null);
      setMarkFailure(null);
    } else setMarkFailure(errorText(t, "clearMark", result.error));
  };
  useEffect(() => {
    void commands.colorSchemes().then((result) => {
      if (result.status === "ok") setSchemes(result.data.schemes);
    });
  }, []);
  // The person's highlighting rules (TERM-14), for the Terminal section.
  const [highlightRules, setHighlightRules] = useState<readonly HighlightRuleItem[]>([]);
  useEffect(() => {
    void commands.getSettings().then((result) => {
      if (result.status === "ok") setHighlightRules(result.data.settings.highlightRules);
    });
  }, []);
  // The tools there are (the person's and the app's), for the Tools section (SSH-128).
  const [toolList, setToolList] = useState<readonly ToolDefinitionItem[]>([]);
  useEffect(() => {
    void commands.toolsPage().then((result) => {
      if (result.status === "ok") setToolList(result.data.all);
    });
  }, []);
  /** A scheme's name, or its id with a note when the person does not have it. */
  const schemeName = (id: string) =>
    schemes.find((scheme) => scheme.id === id)?.colors.name ?? t("schemes.notYours", { name: id });
  const check = useCheck();
  const id = useId();
  const field = (name: string) => `${id}-${name}`;
  const set = <K extends keyof Form>(name: K, value: Form[K]) => {
    setForm((current) => ({ ...current, [name]: value }));
    if (problem?.field === name) setProblem(null);
  };
  // A folder keeps the defaults of its SSH servers whatever its own protocol is.
  const ssh = form.protocol === "ssh" || folder !== null;
  /** A shell of this computer (SSH-108): no server, so no host, route or session. */
  const local = form.protocol === "local" && folder === null;
  /** Only the personal folder can hold a local shell: a team folder cannot name a program. */
  const personal = mode.kind === "add" ? team === null : mode.kind !== "folder" && mode.key.folder === null;

  /** The highlighting rules are the person's own: a team folder's choice of them is never used,
   *  so its connections offer none. */
  const ownHighlight = folder === null ? personal : folder.team === null;

  const loadProfiles = useCallback(async () => {
    const result = await commands.listProfiles();
    if (result.status === "ok") setProfiles(result.data.filter((p) => p.problem === null).map((p) => p.name));
  }, []);
  useEffect(() => {
    void loadProfiles();
  }, [loadProfiles]);
  useEffect(() => {
    if (key === null) return;
    void commands.connectionInherited(key).then((result) => {
      if (result.status === "ok") setInherited(result.data);
    });
  }, [key]);
  useEffect(() => {
    if (folder === null) return;
    void commands.folderInherited({ team: folder.team, path: folder.path }).then((result) => {
      if (result.status === "ok") setInherited(result.data);
    });
  }, [folder]);

  const from = (name: string) => inherited.find((item) => item.field === name) ?? null;
  const placeholder = (name: string, fallback?: string) => from(name)?.value ?? fallback;
  const inheritedHelp = (name: string, help?: string) => {
    const item = from(name);
    return item ? t("editor.inheritedFrom", { file: item.from }) : help;
  };
  // A section the protocol has no fields in has no tab; the protocol is chosen in General.
  const tabs = folder === null ? sectionsFor(form.protocol) : SECTIONS;
  const shown: Section = tabs.includes(tab) ? tab : "general";
  const tabTitle = (section: Section): string => {
    switch (section) {
      case "general":
        return t("editor.general");
      case "authentication":
        return t("editor.authentication");
      case "route":
        return t("editor.route");
      case "terminal":
        return t("editor.terminal");
      case "session":
        return t("editor.session");
      case "files":
        return t("editor.files");
      case "forwards":
        return t("forwards.title");
      case "tools":
        return t("tools.title");
      default: {
        const unknown: never = section;
        return unknown;
      }
    }
  };

  /** Saves the form; the connection's key, or `null` when there was something to fix. */
  const save = async (): Promise<ConnectionKeyItem_Serialize | null> => {
    // A new connection of a team folder says nothing of the person's own rules.
    const checked = fieldsOf(key === null && !ownHighlight ? { ...form, terminalHighlight: { kind: "default" } } : form);
    if ("problem" in checked) {
      setProblem(checked.problem);
      // The field's tab shows, and the focus goes to the field (the effect below).
      setTab(sectionOf(checked.problem));
      return null;
    }
    setSaving(true);
    setFailure(null);
    let savedKey: ConnectionKeyItem_Serialize;
    if (key === null) {
      const added = await commands.addConnection(checked.ok, team);
      setSaving(false);
      if (added.status === "error") {
        setFailure(errorText(t, "save", added.error));
        return null;
      }
      savedKey = added.data.key;
      onCleared(added.data.cleared);
    } else {
      const edited = await commands.editConnection(key, checked.ok);
      setSaving(false);
      if (edited.status === "error") {
        setFailure(errorText(t, "save", edited.error));
        return null;
      }
      savedKey = key;
      if (edited.data.length > 0) onPasswordsLeft(edited.data);
    }
    setKey(savedKey);
    setSaved(form);
    return savedKey;
  };

  /** Saves a folder's defaults; whether it did. */
  const saveFolder = async (of: Folder): Promise<boolean> => {
    const checked = fieldsOf(form, "folder");
    if ("problem" in checked) {
      setProblem(checked.problem);
      setTab(sectionOf(checked.problem));
      return false;
    }
    setSaving(true);
    setFailure(null);
    const result = await commands.editFolder({ team: of.team, path: of.path }, checked.ok);
    setSaving(false);
    if (result.status === "error") setFailure(errorText(t, "saveFolder", result.error));
    return result.status === "ok";
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (saving) return;
    if (mode.kind === "folder") {
      if (await saveFolder(mode.folder)) mode.onSaved();
      return;
    }
    const savedKey = await save();
    if (savedKey) onSaved(savedKey);
  };

  const test = async () => {
    if (saving || check.state.kind === "running") return;
    let testKey = key;
    if (testKey === null || form !== saved) {
      testKey = await save();
      if (testKey === null) return;
      onChanged(testKey);
    }
    const target = testKey;
    await check.start(() => commands.testConnection(target));
  };

  useEffect(() => {
    if (problem) {
      const target = "row" in problem ? `${problem.field}-${problem.row}` : problem.field;
      document.getElementById(field(target))?.focus();
    }
  });

  const authChoices: { value: AuthChoice; label: string }[] = [
    {
      value: "default",
      label: from("auth") ? t("editor.asFolders", { value: from("auth")?.value }) : t("connectionDialog.authDefault"),
    },
    { value: "agent", label: t("connectionDialog.authAgent") },
    { value: "key", label: t("connectionDialog.authKey") },
    { value: "password", label: t("connectionDialog.authPassword") },
    { value: "keyboardInteractive", label: t("connectionDialog.authKeyboard") },
    { value: "several", label: t("editor.authSeveral") },
  ];
  const switchChoices = (name: string): { value: Switch; label: string }[] => {
    const folder = from(name);
    return [
      {
        value: "default",
        label: folder
          ? t("editor.asFolders", { value: folder.value === "true" ? t("editor.on") : t("editor.off") })
          : t("editor.defaultOff"),
      },
      { value: "on", label: t("editor.on") },
      { value: "off", label: t("editor.off") },
    ];
  };
  const tunnelValue = (choice: TunnelChoice) =>
    choice.kind === "profile" ? `profile:${choice.name}` : choice.kind;
  const tunnelOptions = [
    {
      value: "default",
      label: from("tunnel")
        ? t("editor.asFolders", { value: from("tunnel")?.value || t("editor.noProfile") })
        : t("editor.noProfile"),
    },
    { value: "none", label: t("editor.noProfileEver") },
    ...[...new Set([...profiles, ...(form.tunnel.kind === "profile" ? [form.tunnel.name] : [])])].map((name) => ({
      value: `profile:${name}`,
      label: name,
    })),
  ];
  const problemText = (name: FormProblem["field"]): string | null => {
    if (problem?.field !== name || "row" in problem) return null;
    switch (name) {
      case "host":
        return t("connectionDialog.hostRequired");
      case "port":
        return t("connectionDialog.portInvalid");
      case "connectTimeout":
        return t("editor.timeoutInvalid");
      case "keepaliveInterval":
        return t("editor.keepaliveIntervalInvalid");
      case "keepaliveCount":
        return t("editor.keepaliveCountInvalid");
      case "knockPause":
        return t("editor.knockPauseInvalid");
      case "filesPort":
        return t("connectionDialog.portInvalid");
      case "knock":
      case "forward":
      case "tool":
      case "sessionEnv":
        return null;
      default: {
        const unknown: never = name;
        return unknown;
      }
    }
  };
  const rowProblem = (name: "knock" | "forward" | "tool" | "sessionEnv", row: number) =>
    problem?.field === name && "row" in problem && problem.row === row;

  const setKnock = (rows: KnockRow[]) => {
    setForm((current) => ({ ...current, knock: rows }));
    if (problem?.field === "knock") setProblem(null);
  };
  const setForwards = (rows: ForwardRow[]) => {
    setForm((current) => ({ ...current, forwards: rows }));
    if (problem?.field === "forward") setProblem(null);
  };
  const setTools = (rows: ToolRow[]) => {
    setForm((current) => ({ ...current, tools: rows }));
    if (problem?.field === "tool") setProblem(null);
  };
  /** A tool's name in the person's language, with why it cannot start here when it cannot. */
  const toolLabel = (name: string) => {
    const known = toolList.find((tool) => tool.name === name);
    const named = toolName(name, known?.builtIn ?? false);
    const shown = t(named.key, { ...named.values });
    const missing = setupText(known?.setup ?? { kind: "notSetUp" });
    return missing === null ? shown : t("tools.withProblem", { tool: shown, problem: t(missing.key, { ...missing.values }) });
  };
  const toolOptions = (current: string) =>
    [...new Set([...toolList.map((tool) => tool.name), ...(current === "" ? [] : [current])])].map((name) => ({ value: name, label: toolLabel(name) }));
  const opener = form.tools.findIndex((tool) => tool.open);
  const setEnv = (rows: EnvRow[]) => {
    setForm((current) => ({ ...current, sessionEnv: rows }));
    if (problem?.field === "sessionEnv") setProblem(null);
  };

  return (
    <Dialog
      title={folder !== null ? t("folders.defaultsTitle", { name: folder.name }) : viewing ? t("connectionDialog.viewTitle") : key === null ? t("connectionDialog.addTitle") : t("connectionDialog.editTitle")}
      size="lg"
      tabbed
      onCancel={onCancel}
    >
      <form className="form editor editor-tabbed" noValidate onSubmit={(event) => void submit(event)}>
        {/* The sections are a horizontal tablist with one tab stop (SSH-269): ← → Home End
            choose one, and Tab goes on to its first field. Outside the fieldset, so a
            read-only server's tabs still change. */}
        <div
          className="editor-tabs"
          role="tablist"
          aria-label={t("editor.sections")}
          onKeyDown={(event) => {
            const to = rovingTarget(event.key, tabs.indexOf(shown), tabs.length, "horizontal");
            const which = to === null ? undefined : tabs[to];
            if (which === undefined) return;
            event.preventDefault();
            document.getElementById(`${id}-tab-${which}`)?.focus();
            setTab(which);
          }}
        >
          {tabs.map((section) => (
            <button
              key={section}
              id={`${id}-tab-${section}`}
              type="button"
              role="tab"
              className="editor-tab"
              aria-selected={section === shown}
              aria-controls={`${id}-panel`}
              tabIndex={section === shown ? 0 : -1}
              onClick={() => setTab(section)}
            >
              {tabTitle(section)}
            </button>
          ))}
        </div>
        <div className="editor-scroll">
        {addedFromProposal !== null && (
          <p className="dialog-note editor-mark" role="note">
            <Icon name="fromAgent" />
            <span>
              {t("editor.fromProposal", {
                date: new Intl.DateTimeFormat(i18n.language, { dateStyle: "medium" }).format(new Date(addedFromProposal)),
              })}
            </span>
            <button type="button" className="button" onClick={() => void clearMark()}>
              {t("editor.clearMark")}
            </button>
          </p>
        )}
        {markFailure !== null && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{markFailure}</span>
          </p>
        )}
        {viewing && (
          <p className="dialog-note" role="status">
            {t("connectionDialog.readOnlyNote")}
          </p>
        )}
        {folder !== null && <p className="dialog-note">{t("folders.defaultsNote")}</p>}
        <section id={`${id}-panel`} className="editor-panel" role="tabpanel" aria-labelledby={`${id}-tab-${shown}`}>
        {!said.has(shown) && <p className="editor-panel-note">{t("editor.sectionInherited")}</p>}
        <fieldset className="editor-fieldset" disabled={viewing}>
        {shown === "general" && (
        <>
          {places.length > 1 && (
            <SelectField
              id={field("place")}
              label={t("places.saveIn")}
              value={team ?? ""}
              options={places.map((place) => ({
                value: place.team ?? "",
                label: place.name ?? t("places.personal"),
              }))}
              onChange={(value) => setTeam(value === "" ? null : value)}
              help={t("places.saveInHelp")}
            />
          )}
          {folder === null && (
            <TextField
              id={field("name")}
              label={t("connectionDialog.name")}
              value={form.name}
              onChange={(value) => set("name", value)}
              help={t("connectionDialog.nameHelp")}
              autoFocus
            />
          )}
          <TextField
            id={field("description")}
            label={t("editor.description")}
            value={form.description}
            onChange={(value) => set("description", value)}
            autoFocus={folder !== null}
          />
          <div className="field-row">
            <TextField
              className="field field-grow"
              id={field("tags")}
              label={t("editor.tags")}
              value={form.tags}
              onChange={(value) => set("tags", value)}
              placeholder={placeholder("tags")}
              help={inheritedHelp("tags", t("editor.tagsHelp"))}
            />
            <TextField
              className="field field-grow"
              id={field("env")}
              label={t("editor.environment")}
              value={form.env}
              onChange={(value) => set("env", value)}
              placeholder={placeholder("env")}
              help={inheritedHelp("env", t("editor.environmentHelp"))}
              code
            />
          </div>
          <SelectField
            id={field("protocol")}
            label={t("connectionDialog.protocol")}
            value={form.protocol}
            options={[
              { value: "ssh", label: t("protocols.ssh") },
              { value: "telnet", label: t("protocols.telnet") },
              ...(personal || form.protocol === "local" ? [{ value: "local" as const, label: t("protocols.local") }] : []),
            ]}
            onChange={(value) => set("protocol", value)}
          />
          {local && (
            <>
              <TextField
                id={field("program")}
                label={t("localShell.program")}
                value={form.program}
                onChange={(value) => set("program", value)}
                help={t("localShell.programHelp")}
                code
              />
              <TextField
                id={field("args")}
                label={t("localShell.args")}
                value={form.args}
                onChange={(value) => set("args", value)}
                help={t("localShell.argsHelp")}
                code
              />
              {!personal && <p className="dialog-warning"><Icon name="error" /><span>{t("localShell.onlyPersonal")}</span></p>}
            </>
          )}
          {!local && (
          <div className="field-row">
            {folder === null && (
              <TextField
                className="field field-grow"
                id={field("host")}
                label={t("connectionDialog.host")}
                value={form.host}
                onChange={(value) => set("host", value)}
                error={problemText("host")}
                code
              />
            )}
            <TextField
              className="field field-port"
              id={field("port")}
              label={t("connectionDialog.port")}
              value={form.port}
              onChange={(value) => set("port", value)}
              placeholder={placeholder("port", String(defaultPort(form.protocol)))}
              help={inheritedHelp("port")}
              numeric
              code
            />
          </div>
          )}
          {problemText("port") && (
            <p id={field("port-error")} className="field-error">
              <Icon name="error" />
              {problemText("port")}
            </p>
          )}
          {form.protocol === "telnet" && (
            <>
              {/* TERM-9: the editor says that Telnet is not encrypted. */}
              <p className="dialog-warning">
                <Icon name="unencrypted" />
                <span>{t("connectionDialog.telnetUnencrypted")}</span>
              </p>
              {folder === null && <p className="dialog-note">{t("connectionDialog.telnetNote")}</p>}
            </>
          )}
        </>
        )}

        {shown === "authentication" && (
          <>
            <TextField
              id={field("user")}
              label={t("connectionDialog.user")}
              value={form.user}
              onChange={(value) => set("user", value)}
              placeholder={placeholder("user")}
              help={inheritedHelp("user", t("connectionDialog.userHelp"))}
              code
            />
            <SelectField
              id={field("auth")}
              label={t("connectionDialog.auth")}
              value={form.auth}
              options={authChoices}
              onChange={(value) => set("auth", value)}
              help={from("auth") ? t("editor.inheritedFrom", { file: from("auth")?.from }) : null}
            />
            {form.auth === "several" && (
              <MethodList
                label={t("editor.authOrder")}
                steps={form.authSteps}
                onChange={(steps) => set("authSteps", steps)}
              />
            )}
            <TextField
              id={field("key")}
              label={t("connectionDialog.identityFile")}
              value={form.identityFile}
              onChange={(value) => set("identityFile", value)}
              placeholder={placeholder("identity_file")}
              help={inheritedHelp("identity_file", t("connectionDialog.identityFileHelp"))}
              code
            />
            {folder === null && (
              <TextField
                id={field("certificate")}
                label={t("editor.certificate")}
                value={form.certificate}
                onChange={(value) => set("certificate", value)}
                help={t("editor.certificateHelp")}
                code
              />
            )}
            <TextField
              id={field("password")}
              label={t("editor.password")}
              value={form.password}
              onChange={(value) => set("password", value)}
              placeholder={placeholder("password")}
              help={inheritedHelp("password", t("editor.passwordHelp"))}
              code
            />
          </>
        )}

        {shown === "route" && (
        <>
          <div className="field-row field-row-end">
            <div className="field-grow">
              <SelectField
                id={field("tunnel")}
                label={t("editor.profile")}
                value={tunnelValue(form.tunnel)}
                options={tunnelOptions}
                onChange={(value) =>
                  set(
                    "tunnel",
                    value === "default"
                      ? { kind: "default" }
                      : value === "none"
                        ? { kind: "none" }
                        : { kind: "profile", name: value.slice("profile:".length) },
                  )
                }
                help={from("tunnel") ? t("editor.inheritedFrom", { file: from("tunnel")?.from }) : t("editor.profileHelp")}
              />
            </div>
            <button type="button" className="button" onClick={() => setEditingProfiles(true)}>
              {t("profiles.manage")}
            </button>
          </div>
          {ssh && (
            <>
              <SelectField
                id={field("legacy")}
                label={t("legacy.label")}
                value={form.legacy}
                options={switchChoices("legacy_algorithms")}
                onChange={(value) => set("legacy", value)}
                help={from("legacy_algorithms") ? t("editor.inheritedFrom", { file: from("legacy_algorithms")?.from }) : t("legacy.help")}
              />
              {(form.legacy === "on" || (form.legacy === "default" && from("legacy_algorithms")?.value === "true")) && (
                // ADR-019: where it is on, the editor says what it costs.
                <p className="dialog-warning" role="note">
                  <Icon name="unencrypted" />
                  <span>{t("legacy.warning")}</span>
                </p>
              )}
            </>
          )}
          <TextField
            id={field("connectTimeout")}
            label={t("editor.connectTimeout")}
            value={form.connectTimeout}
            onChange={(value) => set("connectTimeout", value)}
            placeholder={placeholder("connect_timeout", "15")}
            help={inheritedHelp("connect_timeout", t("editor.connectTimeoutHelp"))}
            error={problemText("connectTimeout")}
            numeric
          />
          <fieldset className="row-list">
            <legend>{t("editor.knock")}</legend>
            <p className="field-help">
              {from("knock") && form.knock.length === 0
                ? t("editor.knockInherited", { value: from("knock")?.value, file: from("knock")?.from })
                : t("editor.knockHelp")}
            </p>
            {form.knock.map((row, index) => (
              // Rows have no identity but their place; they are edited in place.
              <div key={index} className="list-row">
                <TextField
                  className="field field-port"
                  id={field(`knock-${index}`)}
                  label={t("editor.knockPort", { number: index + 1 })}
                  value={row.port}
                  onChange={(value) => setKnock(form.knock.map((r, i) => (i === index ? { ...r, port: value } : r)))}
                  error={rowProblem("knock", index) ? t("connectionDialog.portInvalid") : null}
                  numeric
                  code
                />
                <SelectField
                  id={field(`knock-protocol-${index}`)}
                  label={t("editor.knockProtocol")}
                  value={row.udp ? "udp" : "tcp"}
                  options={[
                    { value: "tcp", label: "TCP" },
                    { value: "udp", label: "UDP" },
                  ]}
                  onChange={(value) => setKnock(form.knock.map((r, i) => (i === index ? { ...r, udp: value === "udp" } : r)))}
                />
                <button
                  type="button"
                  className="icon-button"
                  aria-label={t("editor.removeKnock", { number: index + 1 })}
                  title={t("editor.removeKnock", { number: index + 1 })}
                  onClick={() => setKnock(form.knock.filter((_, i) => i !== index))}
                >
                  <Icon name="remove" />
                </button>
              </div>
            ))}
            <div>
              <button type="button" className="button" onClick={() => setKnock([...form.knock, { port: "", udp: false }])}>
                <Icon name="add" />
                {t("editor.addKnock")}
              </button>
            </div>
            {form.knock.length > 0 && (
              <TextField
                className="field field-port"
                id={field("knockPause")}
                label={t("editor.knockPause")}
                value={form.knockPause}
                onChange={(value) => set("knockPause", value)}
                placeholder={placeholder("knock_pause_ms", "200")}
                error={problemText("knockPause")}
                numeric
              />
            )}
          </fieldset>
        </>
        )}

        {shown === "terminal" && (
        <>
          <div className="field-row">
            <TextField
              className="field field-grow"
              id={field("terminalType")}
              label={t("editor.terminalType")}
              value={form.terminalType}
              onChange={(value) => set("terminalType", value)}
              placeholder={placeholder("terminal.type")}
              help={inheritedHelp("terminal.type", t("editor.terminalTypeHelp"))}
              code
            />
            <TextField
              className="field field-grow"
              id={field("terminalEncoding")}
              label={t("editor.encoding")}
              value={form.terminalEncoding}
              onChange={(value) => set("terminalEncoding", value)}
              placeholder={placeholder("terminal.encoding", "utf-8")}
              help={inheritedHelp("terminal.encoding", t("editor.encodingHelp"))}
              code
            />
          </div>
          <SelectField
            id={field("terminalScheme")}
            label={t("schemes.label")}
            value={form.terminalScheme}
            options={[
              {
                value: "",
                label: from("terminal.scheme")
                  ? t("editor.asFolders", { value: schemeName(from("terminal.scheme")?.value ?? "") })
                  : t("schemes.yourDefault"),
              },
              ...schemes
                .filter((scheme) => scheme.id !== form.terminalScheme)
                .map((scheme) => ({ value: scheme.id, label: scheme.colors.name })),
              ...(form.terminalScheme !== ""
                ? [{ value: form.terminalScheme, label: schemeName(form.terminalScheme) }]
                : []),
            ]}
            onChange={(value) => set("terminalScheme", value)}
            help={from("terminal.scheme") ? t("editor.inheritedFrom", { file: from("terminal.scheme")?.from }) : t("schemes.help")}
          />
          {ownHighlight && (
            <HighlightField
              id={field("terminalHighlight")}
              rules={highlightRules}
              choice={form.terminalHighlight}
              inherited={from("terminal.highlight")}
              onChange={(choice) => set("terminalHighlight", choice)}
            />
          )}
        </>
        )}

        {shown === "session" && (
        <>
          {ssh && (
            <>
              <TextField
                id={field("sessionCommand")}
                label={t("editor.command")}
                value={form.sessionCommand}
                onChange={(value) => set("sessionCommand", value)}
                placeholder={placeholder("session.command")}
                help={inheritedHelp("session.command", t("editor.commandHelp"))}
                code
              />
              <TextField
                id={field("sessionStartDirectory")}
                label={t("editor.startDirectory")}
                value={form.sessionStartDirectory}
                onChange={(value) => set("sessionStartDirectory", value)}
                placeholder={placeholder("session.start_directory")}
                help={inheritedHelp("session.start_directory", t("editor.startDirectoryHelp"))}
                code
              />
              <TextField
                id={field("sessionLoginCommands")}
                label={t("editor.loginCommands")}
                value={form.sessionLoginCommands}
                onChange={(value) => set("sessionLoginCommands", value)}
                placeholder={placeholder("session.login_commands")}
                help={inheritedHelp("session.login_commands", t("editor.loginCommandsHelp"))}
                lines={3}
                code
              />
              <fieldset className="row-list">
                <legend>{t("editor.environmentVariables")}</legend>
                {inherited
                  .filter((item) => item.field.startsWith("session.env."))
                  .map((item) => (
                    <p key={item.field} className="field-help">
                      {t("editor.variableInherited", {
                        name: item.field.slice("session.env.".length),
                        value: item.value,
                        file: item.from,
                      })}
                    </p>
                  ))}
                {form.sessionEnv.map((row, index) => (
                  <div key={index} className="list-row">
                    <TextField
                      className="field field-grow"
                      id={field(`sessionEnv-${index}`)}
                      label={t("editor.variableName", { number: index + 1 })}
                      value={row.name}
                      onChange={(value) => setEnv(form.sessionEnv.map((r, i) => (i === index ? { ...r, name: value } : r)))}
                      error={rowProblem("sessionEnv", index) ? t("editor.variableNameInvalid") : null}
                      code
                    />
                    <TextField
                      className="field field-grow"
                      id={field(`sessionEnv-value-${index}`)}
                      label={t("editor.variableValue", { number: index + 1 })}
                      value={row.value}
                      onChange={(value) => setEnv(form.sessionEnv.map((r, i) => (i === index ? { ...r, value } : r)))}
                      code
                    />
                    <button
                      type="button"
                      className="icon-button"
                      aria-label={t("editor.removeVariable", { number: index + 1 })}
                      title={t("editor.removeVariable", { number: index + 1 })}
                      onClick={() => setEnv(form.sessionEnv.filter((_, i) => i !== index))}
                    >
                      <Icon name="remove" />
                    </button>
                  </div>
                ))}
                <div>
                  <button type="button" className="button" onClick={() => setEnv([...form.sessionEnv, { name: "", value: "" }])}>
                    <Icon name="add" />
                    {t("editor.addVariable")}
                  </button>
                </div>
              </fieldset>
              <div className="field-row">
                <div className="field-grow">
                  <SelectField
                    id={field("agentForwarding")}
                    label={t("editor.agentForwarding")}
                    value={form.agentForwarding}
                    options={switchChoices("session.agent_forwarding")}
                    onChange={(value) => set("agentForwarding", value)}
                    help={inheritedHelp("session.agent_forwarding", t("editor.agentForwardingHelp"))}
                  />
                </div>
                <div className="field-grow">
                  <SelectField
                    id={field("x11")}
                    label={t("editor.x11")}
                    value={form.x11}
                    options={switchChoices("session.x11")}
                    onChange={(value) => set("x11", value)}
                    help={inheritedHelp("session.x11", t("editor.x11Help"))}
                  />
                </div>
              </div>
              <div className="field-row">
                <div className="field-grow">
                  <SelectField
                    id={field("sessionLog")}
                    label={t("editor.sessionLog")}
                    help={t("editor.sessionLogHelp")}
                    value={form.sessionLog}
                    options={switchChoices("session.log")}
                    onChange={(value) => set("sessionLog", value)}
                  />
                </div>
              </div>
            </>
          )}
          <div className="field-row">
            <TextField
              className="field field-grow"
              id={field("keepaliveInterval")}
              label={t("editor.keepaliveInterval")}
              value={form.keepaliveInterval}
              onChange={(value) => set("keepaliveInterval", value)}
              placeholder={placeholder("keepalive_interval")}
              help={inheritedHelp("keepalive_interval", t("editor.keepaliveIntervalHelp"))}
              error={problemText("keepaliveInterval")}
              numeric
            />
            <TextField
              className="field field-grow"
              id={field("keepaliveCount")}
              label={t("editor.keepaliveCount")}
              value={form.keepaliveCount}
              onChange={(value) => set("keepaliveCount", value)}
              placeholder={placeholder("keepalive_count", "3")}
              help={inheritedHelp("keepalive_count", t("editor.keepaliveCountHelp"))}
              error={problemText("keepaliveCount")}
              numeric
            />
          </div>
        </>
        )}

        {shown === "files" && (
          <>
            <SelectField
              id={field("filesProtocol")}
              label={t("editor.filesProtocol")}
              value={form.filesProtocol}
              options={[
                {
                  value: "default",
                  label: from("files.protocol")
                    ? t("editor.asFolders", { value: from("files.protocol")?.value })
                    : t("editor.filesProtocolDefault"),
                },
                { value: "sftp", label: t("editor.filesSftp") },
                { value: "scp", label: t("editor.filesScp") },
              ]}
              onChange={(value) => set("filesProtocol", value)}
              help={from("files.protocol") ? t("editor.inheritedFrom", { file: from("files.protocol")?.from }) : null}
            />
            <div className="field-row">
              <TextField
                className="field field-port"
                id={field("filesPort")}
                label={t("editor.filesPort")}
                value={form.filesPort}
                onChange={(value) => set("filesPort", value)}
                placeholder={placeholder("files.port")}
                help={inheritedHelp("files.port", t("editor.filesPortHelp"))}
                error={problemText("filesPort")}
                numeric
              />
              <TextField
                className="field field-grow"
                id={field("filesNameEncoding")}
                label={t("editor.filesNameEncoding")}
                value={form.filesNameEncoding}
                onChange={(value) => set("filesNameEncoding", value)}
                placeholder={placeholder("files.name_encoding", "utf-8")}
                help={inheritedHelp("files.name_encoding", t("editor.filesNameEncodingHelp"))}
                code
              />
            </div>
          </>
        )}

        {shown === "forwards" && (
          <>
            <div className="row-list">
              <p className="field-help">
                {from("forwards") && form.forwards.length === 0
                  ? t("forwards.inherited", { value: from("forwards")?.value, file: from("forwards")?.from })
                  : t("forwards.help")}
              </p>
              {form.forwards.map((row, index) => (
                // Rows have no identity but their place; they are edited in place.
                <div key={index} className="list-row forward-row">
                  <SelectField
                    id={field(`forward-kind-${index}`)}
                    label={t("forwards.kind")}
                    value={row.kind}
                    options={[
                      { value: "local", label: t("forwards.kindLocal") },
                      { value: "remote", label: t("forwards.kindRemote") },
                      { value: "dynamic", label: t("forwards.kindDynamic") },
                    ]}
                    onChange={(value) =>
                      setForwards(form.forwards.map((r, i) => (i === index ? { ...r, kind: value as ForwardRow["kind"] } : r)))
                    }
                  />
                  <TextField
                    className="field field-port"
                    id={field(`forward-port-${index}`)}
                    label={t("forwards.port")}
                    value={row.port}
                    onChange={(value) => setForwards(form.forwards.map((r, i) => (i === index ? { ...r, port: value } : r)))}
                    error={rowProblem("forward", index) ? t("forwards.invalid") : null}
                    numeric
                    code
                  />
                  <SelectField
                    id={field(`forward-starts-${index}`)}
                    label={t("forwards.starts")}
                    value={row.withSession ? "session" : "alone"}
                    options={[
                      { value: "alone", label: t("forwards.startsAlone") },
                      { value: "session", label: t("forwards.startsWithSession") },
                    ]}
                    onChange={(value) =>
                      setForwards(form.forwards.map((r, i) => (i === index ? { ...r, withSession: value === "session" } : r)))
                    }
                  />
                  {row.kind !== "dynamic" && (
                    <>
                      <TextField
                        className="field field-grow"
                        id={field(`forward-to-host-${index}`)}
                        label={t("forwards.toHost")}
                        value={row.toHost}
                        onChange={(value) => setForwards(form.forwards.map((r, i) => (i === index ? { ...r, toHost: value } : r)))}
                        code
                      />
                      <TextField
                        className="field field-port"
                        id={field(`forward-to-port-${index}`)}
                        label={t("forwards.toPort")}
                        value={row.toPort}
                        onChange={(value) => setForwards(form.forwards.map((r, i) => (i === index ? { ...r, toPort: value } : r)))}
                        numeric
                        code
                      />
                    </>
                  )}
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={t("forwards.remove", { number: index + 1 })}
                    title={t("forwards.remove", { number: index + 1 })}
                    onClick={() => setForwards(form.forwards.filter((_, i) => i !== index))}
                  >
                    <Icon name="remove" />
                  </button>
                </div>
              ))}
              <div>
                <button
                  type="button"
                  className="button"
                  onClick={() => setForwards([...form.forwards, { kind: "local", port: "", toHost: "127.0.0.1", toPort: "", withSession: false }])}
                >
                  <Icon name="add" />
                  {t("forwards.add")}
                </button>
              </div>
            </div>
          </>
        )}

        {shown === "tools" && (
        <>
          <div className="row-list">
            <p className="field-help">
              {from("tools") && form.tools.length === 0
                ? t("tools.inherited", { value: from("tools")?.value, file: from("tools")?.from })
                : t("tools.help")}
            </p>
            {form.tools.map((row, index) => {
              const definition = toolList.find((tool) => tool.name === row.name);
              const web = definition !== undefined && takesWebPage(definition.args);
              const change = (next: Partial<ToolRow>) => setTools(form.tools.map((r, i) => (i === index ? { ...r, ...next } : r)));
              return (
                // Rows have no identity but their place; they are edited in place.
                <div key={index} className="list-row forward-row">
                  <SelectField
                    id={field(`tool-${index}`)}
                    label={t("tools.tool")}
                    value={row.name}
                    options={toolOptions(row.name)}
                    onChange={(value) => change({ name: value })}
                  />
                  <TextField
                    className="field field-port"
                    id={field(`tool-port-${index}`)}
                    label={t("tools.port")}
                    value={row.port}
                    placeholder={definition?.port === null || definition === undefined ? undefined : String(row.scheme === "https" && definition.port === 80 ? 443 : definition.port)}
                    onChange={(value) => change({ port: value })}
                    error={rowProblem("tool", index) ? t("tools.invalid") : null}
                    numeric
                    code
                  />
                  {web && (
                    <>
                      <SelectField
                        id={field(`tool-scheme-${index}`)}
                        label={t("tools.scheme")}
                        value={row.scheme === "" ? "http" : row.scheme}
                        options={[
                          { value: "http", label: "http" },
                          { value: "https", label: "https" },
                        ]}
                        onChange={(value) => change({ scheme: value === "https" ? "https" : "" })}
                      />
                      <TextField
                        className="field field-grow"
                        id={field(`tool-path-${index}`)}
                        label={t("tools.path")}
                        value={row.path}
                        placeholder="/"
                        onChange={(value) => change({ path: value })}
                        code
                      />
                    </>
                  )}
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={t("tools.remove", { number: index + 1 })}
                    title={t("tools.remove", { number: index + 1 })}
                    onClick={() => setTools(form.tools.filter((_, i) => i !== index))}
                  >
                    <Icon name="remove" />
                  </button>
                </div>
              );
            })}
            <div>
              <button
                type="button"
                className="button"
                onClick={() => {
                  const unused = toolList.find((tool) => !form.tools.some((row) => row.name === tool.name));
                  setTools([...form.tools, { name: unused?.name ?? "rdp", port: "", open: false, scheme: "", path: "" }]);
                }}
              >
                <Icon name="add" />
                {t("tools.add")}
              </button>
            </div>
            {form.tools.length > 0 && (
              <SelectField
                id={field("tool-opens")}
                label={t("tools.opens")}
                value={opener === -1 ? "" : String(opener)}
                options={[
                  { value: "", label: t("tools.opensTerminal") },
                  ...form.tools.map((row, index) => ({ value: String(index), label: toolLabel(row.name) })),
                ]}
                onChange={(value) => setTools(form.tools.map((row, index) => ({ ...row, open: value !== "" && String(index) === value })))}
                help={t("tools.opensHelp")}
              />
            )}
          </div>
        </>
        )}

        </fieldset>
        </section>
        <CheckResults state={check.state} onCancel={check.cancel} />
        {failure !== null && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{failure}</span>
          </p>
        )}
        </div>
        {viewing ? (
          <div className="dialog-actions">
            <button type="button" className="button" onClick={onCancel}>
              {t("dialog.close")}
            </button>
          </div>
        ) : (
          <div className="dialog-actions">
            {/* A local shell has no route to test. */}
            {!local && folder === null && (
              <button
                type="button"
                className="button dialog-actions-start"
                disabled={saving || check.state.kind === "running"}
                onClick={() => void test()}
                title={form !== saved || key === null ? t("check.savesFirst") : undefined}
              >
                {t("check.test")}
              </button>
            )}
            <button type="button" className="button" onClick={onCancel}>
              {t("dialog.cancel")}
            </button>
            <button type="submit" className="button button-primary" disabled={saving}>
              {folder !== null ? t("folders.defaultsSave") : key === null ? t("connectionDialog.add") : t("connectionDialog.save")}
            </button>
          </div>
        )}
      </form>
      {editingProfiles && (
        <ProfilesDialog
          onClose={() => {
            setEditingProfiles(false);
            void loadProfiles();
          }}
        />
      )}
    </Dialog>
  );
}

