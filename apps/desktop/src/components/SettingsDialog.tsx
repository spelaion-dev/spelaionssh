import { useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { KeptPasswordsItem, LocalShells, LockedItem, SchemeColors, SchemeItem, SettingsLimits, XServerStatusItem } from "../bindings";
import { commands } from "../bindings";
import { errorText } from "../errorText";
import {
  argumentsOf,
  argumentsText,
  fieldOf,
  numberRange,
  SETTINGS_CATEGORIES,
  type Settings,
  type SettingsCategory,
  wholeNumber,
  withField,
} from "../settings";
import { bindings, keysNow, keysOf } from "../keymap";
import { rovingTarget } from "../roving";
import { ShortcutsPage } from "./ShortcutsPage";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";
import { Segmented } from "./Segmented";
import { MoveConnections } from "./MoveConnections";
import { KeysPage } from "./KeysPage";
import type { Offer, UpdateState } from "../updates";
import { showWholeField } from "../wholeField";
import { UpdateStatus } from "./Updates";
import { SchemeEditor } from "./SchemeEditor";
import { UserValues } from "./UserValues";
import { KnownHostsPage } from "./KnownHostsPage";
import { ToolsPage } from "./ToolsPage";
import { SnippetsPage } from "./SnippetsPage";
import { HighlightPage } from "./HighlightPage";

/** Settings, a floating dialog as in SpelaionDB (SSH-154): the categories on the left, the
 *  chosen one on the right. Every change is saved at once by the configuration in
 *  `ssh/settings.toml` and applied to every window (SSH-48); there is no Save button. Escape and
 *  the shortcut that closes a tab close it. `settings` is what the windows last heard;
 *  `problem` says why the file is not used, when it does not load. */
export function SettingsDialog({
  settings,
  problem,
  category,
  onCategory,
  onClose,
  knownHostsQuery = "",
  update,
  onCheckUpdate,
  onInstallUpdate,
  schemes,
  onSchemeDraft,
  onSchemesChanged,
  onSnippetsChanged,
}: {
  settings: Settings;
  problem: string | null;
  category: SettingsCategory;
  onCategory: (category: SettingsCategory) => void;
  onClose: () => void;
  /** What the known hosts page searches for when it opens: the changed-key error's host. */
  knownHostsQuery?: string;
  /** What this window knows of updates (SSH-76), for the Updates category. */
  update: UpdateState;
  onCheckUpdate: () => void;
  onInstallUpdate: (offer: Offer) => void;
  /** The color schemes, as App holds them (SSH-49). */
  schemes: readonly SchemeItem[];
  onSchemeDraft: (id: string, colors: SchemeColors) => void;
  onSchemesChanged: () => void;
  /** The snippets were saved, deleted or imported (SSH-73): the window loads them again. */
  onSnippetsChanged: () => void;
}) {
  const { t } = useTranslation("shell");
  const [limits, setLimits] = useState<SettingsLimits | null>(null);
  const [fonts, setFonts] = useState<readonly string[]>([]);
  const [shells, setShells] = useState<LocalShells | null>(null);
  const [failure, setFailure] = useState<{ field: keyof Settings | null; text: string } | null>(null);
  const id = useId();

  useEffect(() => {
    void commands.settingsLimits().then((result) => {
      if (result.status === "ok") setLimits(result.data);
    });
    void commands.systemFonts().then((result) => {
      if (result.status === "ok") setFonts(result.data);
    });
    void commands.localShells().then((result) => {
      if (result.status === "ok") setShells(result.data);
    });
  }, []);

  /** Saves the settings; why it could not, or `null`. */
  const save = async (next: Settings): Promise<string | null> => {
    setFailure(null);
    const result = await commands.saveSettings(next);
    if (result.status === "ok") return null;
    const error = result.error;
    const text = errorText(t, "saveSettings", error);
    setFailure({ field: error.kind === "invalidSetting" ? fieldOf(error.field) : null, text });
    return text;
  };
  const change = <K extends keyof Settings>(field: K, value: Settings[K]) => void save(withField(settings, field, value));
  const errorFor = (field: keyof Settings) => (failure?.field === field ? failure.text : null);

  const categoryName = (which: SettingsCategory): string => {
    switch (which) {
      case "appearance":
        return t("settings.appearance");
      case "terminal":
        return t("settings.terminal");
      case "scrolling":
        return t("settings.scrolling");
      case "mouse":
        return t("settings.mouse");
      case "tabs":
        return t("settings.tabs");
      case "connections":
        return t("settings.connections");
      case "files":
        return t("settings.files");
      case "keys":
        return t("settings.keys");
      case "values":
        return t("settings.values");
      case "knownHosts":
        return t("settings.knownHosts");
      case "shortcuts":
        return t("settings.shortcuts");
      case "updates":
        return t("settings.updates");
      case "tools":
        return t("settings.tools");
      case "snippets":
        return t("settings.snippets");
      case "schemes":
        return t("settings.schemes");
      case "highlight":
        return t("settings.highlight");
      default: {
        const unknown: never = which;
        return unknown;
      }
    }
  };

  const content = () => {
    switch (category) {
      case "appearance":
        return (
          <>
            <Choice
              id={`${id}-language`}
              label={t("settings.language")}
              value={settings.language}
              options={[
                ["system", t("settings.languageSystem")],
                ["en", t("settings.languageEn")],
                ["es", t("settings.languageEs")],
              ]}
              onChange={(value) => change("language", value)}
            />
            <Choice
              id={`${id}-theme`}
              segmented
              label={t("settings.theme")}
              value={settings.theme}
              options={[
                ["system", t("settings.themeSystem")],
                ["light", t("settings.themeLight")],
                ["dark", t("settings.themeDark")],
              ]}
              onChange={(value) => change("theme", value)}
            />
            <Choice
              id={`${id}-size`}
              label={t("settings.interfaceSize")}
              value={String(settings.interfaceSize)}
              options={(limits?.interfaceSizes ?? [settings.interfaceSize]).map((size) => [
                String(size),
                t("settings.percent", { value: size }),
              ])}
              onChange={(value) => change("interfaceSize", Number(value))}
            />
            <Choice
              id={`${id}-sidebar`}
              segmented
              label={t("settings.sidebar")}
              value={settings.sidebar}
              options={[
                ["left", t("settings.sidebarLeft")],
                ["right", t("settings.sidebarRight")],
              ]}
              onChange={(value) => change("sidebar", value)}
            />
            <Check
              id={`${id}-follow`}
              label={t("settings.followActiveTab")}
              help={t("settings.followActiveTabHelp")}
              checked={settings.followActiveTab}
              onChange={(value) => change("followActiveTab", value)}
            />
          </>
        );
      case "terminal":
        return (
          <>
            <p className="settings-note">{t("settings.terminalNote")}</p>
            <Choice
              id={`${id}-scheme`}
              label={t("schemes.defaultLabel")}
              help={t("schemes.defaultHelp")}
              value={settings.scheme}
              options={[
                ["system", t("schemes.system")],
                ...schemes.map((scheme) => [scheme.id, scheme.colors.name] as const),
                ...(settings.scheme !== "system" && !schemes.some((scheme) => scheme.id === settings.scheme)
                  ? [[settings.scheme, t("schemes.notYours", { name: settings.scheme })] as const]
                  : []),
              ]}
              onChange={(value) => change("scheme", value)}
            />
            <TypedText
              id={`${id}-font`}
              label={t("settings.font")}
              help={t("settings.fontHelp")}
              value={settings.fontFamily ?? ""}
              list={fonts}
              code={false}
              error={errorFor("fontFamily")}
              onCommit={(text) => change("fontFamily", text.trim() === "" ? null : text.trim())}
            />
            <div className="field-row">
              <TypedNumber
                id={`${id}-font-size`}
                label={t("settings.fontSize")}
                value={settings.fontSize}
                range={limits ? numberRange("fontSize", limits) : null}
                error={errorFor("fontSize")}
                onCommit={(value) => change("fontSize", value)}
              />
              <TypedNumber
                id={`${id}-scrollback`}
                label={t("settings.scrollback")}
                value={settings.scrollback}
                range={limits ? numberRange("scrollback", limits) : null}
                error={errorFor("scrollback")}
                onCommit={(value) => change("scrollback", value)}
              />
            </div>
            <Check
              id={`${id}-scrollbar`}
              label={t("settings.scrollbar")}
              checked={settings.scrollbar}
              onChange={(value) => change("scrollbar", value)}
            />
            <Choice
              id={`${id}-cursor`}
              segmented
              label={t("settings.cursorShape")}
              value={settings.cursorShape}
              options={[
                ["block", t("settings.cursorBlock")],
                ["underline", t("settings.cursorUnderline")],
                ["bar", t("settings.cursorBar")],
              ]}
              onChange={(value) => change("cursorShape", value)}
            />
            <Check
              id={`${id}-blink`}
              label={t("settings.cursorBlink")}
              checked={settings.cursorBlink}
              onChange={(value) => change("cursorBlink", value)}
            />
            <Choice
              id={`${id}-bell`}
              label={t("settings.bell")}
              value={settings.bell}
              options={[
                ["visual", t("settings.bellVisual")],
                ["sound", t("settings.bellSound")],
                ["none", t("settings.bellNone")],
              ]}
              onChange={(value) => change("bell", value)}
            />
            <Choice
              id={`${id}-renderer`}
              label={t("settings.renderer")}
              help={t("settings.rendererHelp")}
              value={settings.renderer}
              options={[
                ["webgl", t("settings.rendererWebgl")],
                ["dom", t("settings.rendererDom")],
              ]}
              onChange={(value) => change("renderer", value)}
            />
            <Check
              id={`${id}-environment-border`}
              label={t("settings.environmentBorder")}
              help={t("settings.environmentBorderHelp")}
              checked={settings.environmentBorder}
              onChange={(value) => change("environmentBorder", value)}
            />
            <Check
              id={`${id}-environment-tint`}
              label={t("settings.environmentTint")}
              help={t("settings.environmentTintHelp")}
              checked={settings.environmentTint}
              onChange={(value) => change("environmentTint", value)}
            />
            <TypedText
              id={`${id}-term`}
              label={t("settings.termType")}
              help={t("settings.termTypeHelp")}
              value={settings.termType}
              list={[]}
              code
              error={errorFor("termType")}
              onCommit={(text) => change("termType", text.trim())}
            />
            <h3 className="settings-subheading">{t("localShell.title")}</h3>
            <TypedText
              id={`${id}-local-shell-program`}
              label={t("localShell.program")}
              help={t("localShell.settingsProgramHelp", { program: shells?.defaultProgram ?? "" })}
              value={settings.localShellProgram}
              list={(shells?.found ?? []).map((shell) => shell.path)}
              code
              error={errorFor("localShellProgram")}
              onCommit={(text) => change("localShellProgram", text.trim())}
            />
            <TypedText
              id={`${id}-local-shell-args`}
              label={t("localShell.args")}
              help={t("localShell.argsHelp")}
              value={argumentsText(settings.localShellArgs)}
              list={[]}
              code
              error={errorFor("localShellArgs")}
              onCommit={(text) => change("localShellArgs", argumentsOf(text))}
            />
          </>
        );
      case "scrolling":
        return (
          <>
            <Choice
              id={`${id}-output`}
              label={t("settings.onOutput")}
              help={t("settings.onOutputHelp")}
              value={settings.onOutput}
              options={[
                ["stay", t("settings.onOutputStay")],
                ["end", t("settings.onOutputEnd")],
              ]}
              onChange={(value) => change("onOutput", value)}
            />
          </>
        );
      case "mouse":
        return (
          <>
            <Choice
              id={`${id}-right`}
              label={t("settings.rightButton")}
              value={settings.rightButton}
              options={[
                ["menu", t("settings.rightMenu")],
                ["paste", t("settings.paste")],
              ]}
              onChange={(value) => change("rightButton", value)}
            />
            <Choice
              id={`${id}-middle`}
              label={t("settings.middleButton")}
              value={settings.middleButton}
              options={[
                ["paste", t("settings.paste")],
                ["nothing", t("settings.middleNothing")],
              ]}
              onChange={(value) => change("middleButton", value)}
            />
            <Check
              id={`${id}-select`}
              label={t("settings.selectToCopy")}
              checked={settings.selectToCopy}
              onChange={(value) => change("selectToCopy", value)}
            />
          </>
        );
      case "tabs":
        return (
          <>
            <Check
              id={`${id}-clean-exit`}
              label={t("settings.closeOnCleanExit")}
              help={t("settings.closeOnCleanExitHelp")}
              checked={settings.closeOnCleanExit}
              onChange={(value) => change("closeOnCleanExit", value)}
            />
            <Check
              id={`${id}-reopen-sessions`}
              label={t("settings.reopenSessions")}
              help={t("settings.reopenSessionsHelp")}
              checked={settings.reopenSessions}
              onChange={(value) => change("reopenSessions", value)}
            />
            <Check
              id={`${id}-remote-title`}
              label={t("settings.remoteTitle")}
              help={t("settings.remoteTitleHelp")}
              checked={settings.remoteTitle}
              onChange={(value) => change("remoteTitle", value)}
            />
            <Check
              id={`${id}-tell-lost`}
              label={t("settings.tellLostConnections")}
              help={t("settings.tellLostConnectionsHelp")}
              checked={settings.tellLostConnections}
              onChange={(value) => change("tellLostConnections", value)}
            />
            <Check
              id={`${id}-notifications`}
              label={t("settings.systemNotifications")}
              help={t("settings.systemNotificationsHelp")}
              checked={settings.systemNotifications}
              onChange={(value) => change("systemNotifications", value)}
            />
            <TypedText
              id={`${id}-title`}
              label={t("settings.windowTitle")}
              help={t("settings.windowTitleHelp", { placeholders: (limits?.windowTitlePlaceholders ?? []).join(" ") })}
              value={settings.windowTitle}
              list={[]}
              code
              error={errorFor("windowTitle")}
              onCommit={(text) => change("windowTitle", text)}
            />
            <Choice
              id={`${id}-close`}
              label={t("settings.closeQuestion")}
              value={settings.closeQuestion}
              options={[
                ["liveSession", t("settings.closeLiveSession")],
                ["several", t("settings.closeSeveral")],
              ]}
              onChange={(value) => change("closeQuestion", value)}
            />
            <TypedNumber
              id={`${id}-open-ask-above`}
              label={t("settings.openAskAbove")}
              help={t("settings.openAskAboveHelp")}
              value={settings.openAskAbove}
              range={limits ? numberRange("openAskAbove", limits) : null}
              error={errorFor("openAskAbove")}
              onCommit={(value) => change("openAskAbove", value)}
            />
          </>
        );
      case "connections":
        return (
          <>
            <MoveConnections />
            <TypedNumber
              id={`${id}-keepalive`}
              label={t("settings.keepalive")}
              help={t("settings.keepaliveHelp")}
              value={settings.keepaliveInterval}
              range={limits ? numberRange("keepaliveInterval", limits) : null}
              error={errorFor("keepaliveInterval")}
              onCommit={(value) => change("keepaliveInterval", value)}
            />
            <h3 className="settings-subheading">{t("settings.sessionLog")}</h3>
            <Check
              id={`${id}-log-every-session`}
              label={t("settings.logEverySession")}
              help={t("settings.logEverySessionHelp")}
              checked={settings.logEverySession}
              onChange={(value) => change("logEverySession", value)}
            />
            <TypedText
              id={`${id}-log-directory`}
              label={t("settings.logDirectory")}
              help={t("settings.logDirectoryHelp", { folder: limits?.defaultLogDirectory ?? "" })}
              value={settings.logDirectory}
              list={[]}
              code
              error={errorFor("logDirectory")}
              onCommit={(text) => change("logDirectory", text)}
            />
            <TypedText
              id={`${id}-log-file-name`}
              label={t("settings.logFileName")}
              help={t("settings.logFileNameHelp", { placeholders: (limits?.logFilePlaceholders ?? []).join(" ") })}
              value={settings.logFileName}
              list={[]}
              code
              error={errorFor("logFileName")}
              onCommit={(text) => change("logFileName", text)}
            />
            <Choice
              id={`${id}-log-format`}
              label={t("settings.logFormat")}
              value={settings.logFormat}
              options={[
                ["text", t("settings.logFormatText")],
                ["raw", t("settings.logFormatRaw")],
              ]}
              onChange={(value) => change("logFormat", value)}
            />
            <TypedText
              id={`${id}-x11-display`}
              label={t("settings.x11Display")}
              help={t("settings.x11DisplayHelp")}
              value={settings.x11Display}
              list={[]}
              code
              error={errorFor("x11Display")}
              onCommit={(text) => change("x11Display", text.trim())}
            />
            <h3 className="settings-subheading">{t("settings.xServer")}</h3>
            <TypedText
              id={`${id}-x-server-program`}
              label={t("settings.xServerProgram")}
              help={t("settings.xServerProgramHelp")}
              value={settings.xServerProgram}
              list={[]}
              code
              error={errorFor("xServerProgram")}
              onCommit={(text) => change("xServerProgram", text.trim())}
            />
            <TypedText
              id={`${id}-x-server-args`}
              label={t("settings.xServerArgs")}
              help={t("settings.xServerArgsHelp")}
              value={argumentsText(settings.xServerArgs)}
              list={[]}
              code
              error={errorFor("xServerArgs")}
              onCommit={(text) => change("xServerArgs", argumentsOf(text))}
            />
            <Choice
              id={`${id}-x-server-start`}
              label={t("settings.xServerStart")}
              value={settings.xServerStart}
              options={[
                ["firstSession", t("settings.xServerStartFirstSession")],
                ["withApp", t("settings.xServerStartWithApp")],
                ["never", t("settings.xServerStartNever")],
              ]}
              onChange={(value) => change("xServerStart", value)}
            />
            <XServerControl settings={settings} />
          </>
        );
      case "files":
        return <EditorSetting id={`${id}-editor`} settings={settings} error={errorFor("editor")} onChange={(text) => change("editor", text)} />;
      case "keys":
        return (
          <>
            <UnlockedKeys />
            <TypedNumber
              id={`${id}-lock-unused-keys`}
              label={t("settings.lockUnusedKeys")}
              help={t("settings.lockUnusedKeysHelp")}
              value={settings.lockUnusedKeysAfter}
              range={limits ? numberRange("lockUnusedKeysAfter", limits) : null}
              error={errorFor("lockUnusedKeysAfter")}
              onCommit={(value) => change("lockUnusedKeysAfter", value)}
            />
            <KeysPage />
          </>
        );
      case "values":
        return <UserValues />;
      case "knownHosts":
      case "tools":
      case "snippets":
        // Not settings of `ssh/settings.toml`: these pages are drawn on their own below.
        return null;
      case "shortcuts":
        return <ShortcutsPage settings={settings} onSave={(next) => void save(next)} />;
      case "updates":
        return (
          <>
            <UpdateStatus update={update} onCheck={onCheckUpdate} onInstall={onInstallUpdate} />
            <Check
              id={`${id}-check-updates`}
              label={t("settings.checkOnStart")}
              help={t("settings.checkOnStartHelp")}
              checked={settings.checkUpdatesOnStart}
              onChange={(value) => change("checkUpdatesOnStart", value)}
            />
            <Check
              id={`${id}-prereleases`}
              label={t("settings.prereleases")}
              help={t("settings.prereleasesHelp")}
              checked={settings.offerPrereleases}
              onChange={(value) => change("offerPrereleases", value)}
            />
          </>
        );
      case "schemes":
        return <SchemeEditor schemes={schemes} onDraft={onSchemeDraft} onSaved={onSchemesChanged} />;
      case "highlight":
        return <HighlightPage rules={settings.highlightRules} save={(rules) => save(withField(settings, "highlightRules", rules))} />;
      default: {
        const unknown: never = category;
        return unknown;
      }
    }
  };

  return (
    <Dialog
      title={t("settings.title")}
      size="lg"
      closeLabel={t("settings.close")}
      onCancel={onClose}
      onKeyDown={(event) => {
        // The keys that close a tab close Settings, whatever they are now.
        const keys = keysOf(event.nativeEvent);
        if (keys !== null && keys === keysNow("close_tab")) {
          event.preventDefault();
          onClose();
        }
      }}
    >
      <div className="settings-body">
        {/* The categories are a vertical tablist with one tab stop (SSH-210): ↑ ↓ Home End choose
            one, and Tab goes on to its first field. */}
        <div
          className="settings-nav"
          role="tablist"
          aria-orientation="vertical"
          aria-label={t("settings.categories")}
          onKeyDown={(event) => {
            const at = SETTINGS_CATEGORIES.indexOf(category);
            const to = rovingTarget(event.key, at, SETTINGS_CATEGORIES.length, "vertical");
            const which = to === null ? undefined : SETTINGS_CATEGORIES[to];
            if (which === undefined) return;
            event.preventDefault();
            document.getElementById(`${id}-tab-${which}`)?.focus();
            onCategory(which);
          }}
        >
          {SETTINGS_CATEGORIES.map((which) => (
            <button
              key={which}
              id={`${id}-tab-${which}`}
              type="button"
              role="tab"
              className="settings-nav-item"
              aria-selected={which === category}
              aria-controls={`${id}-panel`}
              tabIndex={which === category ? 0 : -1}
              data-autofocus={which === category ? true : undefined}
              onClick={() => onCategory(which)}
            >
              {categoryName(which)}
            </button>
          ))}
        </div>
        <section id={`${id}-panel`} className="settings-content" onFocus={showWholeField} role="tabpanel" aria-labelledby={`${id}-tab-${category}`}>
          <h3 id={`${id}-category`} className="settings-heading">
            {categoryName(category)}
          </h3>
          {category === "knownHosts" ? (
            <KnownHostsPage query={knownHostsQuery} />
          ) : category === "tools" ? (
            <ToolsPage />
          ) : category === "snippets" ? (
            <SnippetsPage commandKeys={bindings(settings.shortcuts ?? {})} onChanged={onSnippetsChanged} />
          ) : (
            <>
              {/* A scheme is saved with its own button, not as it is changed. */}
              {category !== "schemes" && <p className="settings-intro">{t("settings.intro")}</p>}
              {problem !== null && (
                <p className="settings-banner" role="alert">
                  <Icon name="error" />
                  <span>{t("settings.fileProblem", { detail: problem })}</span>
                </p>
              )}
              {failure !== null && failure.field === null && category !== "highlight" && (
                <p className="settings-banner" role="alert">
                  <Icon name="error" />
                  <span>{failure.text}</span>
                </p>
              )}
              <div className="form">{content()}</div>
            </>
          )}
        </section>
      </div>
    </Dialog>
  );
}

function Help({ id, text }: { id: string; text: string }) {
  return (
    <p id={id} className="field-help">
      {text}
    </p>
  );
}

function FieldError({ id, text }: { id: string; text: string }) {
  return (
    <p id={id} className="field-error">
      <Icon name="error" />
      {text}
    </p>
  );
}

/** A setting chosen from a list; one of a few short options, from a segmented control. */
function Choice<V extends string>({
  id,
  label,
  help,
  value,
  options,
  onChange,
  segmented = false,
}: {
  id: string;
  label: string;
  help?: string;
  value: V;
  options: readonly (readonly [V, string])[];
  onChange: (value: V) => void;
  segmented?: boolean;
}) {
  if (segmented) {
    return (
      <div className="field settings-field">
        <span className="field-label" aria-hidden="true">
          {label}
        </span>
        <Segmented label={label} value={value} options={options} onChange={onChange} describedBy={help ? `${id}-help` : undefined} />
        {help && <Help id={`${id}-help`} text={help} />}
      </div>
    );
  }
  return (
    <div className="field settings-field">
      <label htmlFor={id}>{label}</label>
      <select
        id={id}
        className="input"
        value={value}
        aria-describedby={help ? `${id}-help` : undefined}
        onChange={(event) => {
          const chosen = options.find(([option]) => option === event.target.value);
          if (chosen) onChange(chosen[0]);
        }}
      >
        {options.map(([option, text]) => (
          <option key={option} value={option}>
            {text}
          </option>
        ))}
      </select>
      {help && <Help id={`${id}-help`} text={help} />}
    </div>
  );
}

/** A setting turned on or off. */
/** Settings → Files, "Editor" (SSH-170, FILE-5): a local text editor, or a
 *  program of the person's, run with the file's path as its one argument. Choosing "A program"
 *  shows its field before anything is saved: an empty program is the local text editor
 *  (Notepad, TextEdit, or the first of a fixed list on Linux), whatever the file's type. */
function EditorSetting({
  id,
  settings,
  error,
  onChange,
}: {
  id: string;
  settings: Settings;
  error: string | null;
  onChange: (editor: string) => void;
}) {
  const { t } = useTranslation("shell");
  type Picked = "system" | "program";
  const [picked, setPicked] = useState<Picked>(settings.editor === "" ? "system" : "program");
  useEffect(() => {
    if (settings.editor !== "") setPicked("program");
  }, [settings.editor]);
  return (
    <>
      <Choice<Picked>
        id={`${id}-choice`}
        label={t("settings.editor")}
        help={t("settings.editorHelp")}
        value={picked}
        options={[
          ["system", t("settings.editorSystem")],
          ["program", t("settings.editorProgram")],
        ]}
        onChange={(value) => {
          setPicked(value);
          if (value === "system" && settings.editor !== "") onChange("");
        }}
      />
      {picked === "program" && (
        <TypedText
          id={`${id}-program`}
          label={t("settings.editorProgramPath")}
          help={t("settings.editorProgramPathHelp")}
          value={settings.editor}
          list={[]}
          code
          error={error}
          onCommit={(text) => onChange(text.trim())}
        />
      )}
    </>
  );
}

function Check({
  id,
  label,
  help,
  checked,
  onChange,
}: {
  id: string;
  label: string;
  help?: string;
  checked: boolean;
  onChange: (value: boolean) => void;
}) {
  return (
    <div className="check-field">
      <input
        id={id}
        type="checkbox"
        className="checkbox"
        checked={checked}
        aria-describedby={help ? `${id}-help` : undefined}
        onChange={(event) => onChange(event.target.checked)}
      />
      <div className="check-text">
        <label htmlFor={id}>{label}</label>
        {help && <Help id={`${id}-help`} text={help} />}
      </div>
    </div>
  );
}

/** A typed text, saved when the person leaves the field or presses Enter; Escape puts back
 *  what is saved. */
function TypedText({
  id,
  label,
  help,
  value,
  list,
  code,
  error,
  onCommit,
}: {
  id: string;
  label: string;
  help: string;
  value: string;
  list: readonly string[];
  code: boolean;
  error: string | null;
  onCommit: (text: string) => void;
}) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const commit = () => {
    if (draft !== value) onCommit(draft);
  };
  const described = [`${id}-help`, error ? `${id}-error` : ""].filter(Boolean).join(" ");
  return (
    <div className="field settings-field">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        className={code ? "input input-code" : "input"}
        autoComplete="off"
        spellCheck={false}
        value={draft}
        list={list.length > 0 ? `${id}-list` : undefined}
        aria-invalid={error !== null}
        aria-describedby={described}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") commit();
          if (event.key === "Escape") setDraft(value);
        }}
      />
      {list.length > 0 && (
        <datalist id={`${id}-list`}>
          {list.map((item) => (
            <option key={item} value={item} />
          ))}
        </datalist>
      )}
      {error && <FieldError id={`${id}-error`} text={error} />}
      <Help id={`${id}-help`} text={help} />
    </div>
  );
}

/** A typed whole number, checked against its range before it is saved. */
export function TypedNumber({
  id,
  label,
  help,
  value,
  range,
  error,
  onCommit,
}: {
  id: string;
  label: string;
  help?: string;
  value: number;
  range: { min: number; max: number } | null;
  error: string | null;
  onCommit: (value: number) => void;
}) {
  const { t } = useTranslation("shell");
  const [draft, setDraft] = useState(String(value));
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => setDraft(String(value)), [value]);
  const commit = () => {
    if (!range || draft.trim() === String(value)) {
      setProblem(null);
      return;
    }
    const checked = wholeNumber(draft, range.min, range.max);
    if ("problem" in checked) {
      setProblem(t("settings.numberRange", { min: checked.problem.min, max: checked.problem.max }));
      return;
    }
    setProblem(null);
    onCommit(checked.value);
  };
  const shown = problem ?? error;
  const described = [help ? `${id}-help` : "", shown ? `${id}-error` : ""].filter(Boolean).join(" ");
  return (
    <div className="field settings-field settings-number">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        className="input input-number"
        inputMode="numeric"
        autoComplete="off"
        value={draft}
        aria-invalid={shown !== null}
        aria-describedby={described || undefined}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") commit();
          if (event.key === "Escape") {
            setDraft(String(value));
            setProblem(null);
          }
        }}
      />
      {shown && <FieldError id={`${id}-error`} text={shown} />}
      {help && <Help id={`${id}-help`} text={help} />}
    </div>
  );
}

/** The X server's state, and its Start and Stop (SSH-133). The core decides what each does:
 *  Stop stops only what the app started. */
function XServerControl({ settings }: { settings: Settings }) {
  const { t } = useTranslation("shell");
  const [status, setStatus] = useState<XServerStatusItem | null>(null);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const id = useId();

  useEffect(() => {
    void commands.xServerStatus().then((result) => {
      if (result.status === "ok") setStatus(result.data);
    });
  }, [settings.xServerProgram, settings.x11Display]);

  const start = async () => {
    setBusy(true);
    setFailure(null);
    const result = await commands.startXServer();
    setBusy(false);
    if (result.status === "ok") setStatus(result.data);
    else setFailure(errorText(t, "startXServer", result.error));
  };
  const stop = async () => {
    setBusy(true);
    setFailure(null);
    const result = await commands.stopXServer();
    setBusy(false);
    if (result.status === "ok") setStatus(result.data);
  };

  const stateText = (): string => {
    if (status === null) return "";
    const display = status.display ?? "";
    switch (status.state) {
      case "notSet":
        return t("settings.xServerNotSet");
      case "off":
        return t("settings.xServerOff", { display });
      case "started":
        return t("settings.xServerStarted", { display });
      case "alreadyRunning":
        return t("settings.xServerAlreadyRunning", { display });
      default: {
        const unknown: never = status.state;
        return unknown;
      }
    }
  };

  return (
    <div className="field">
      <p id={id} className="field-help" role="status">
        {busy ? t("settings.xServerStarting") : stateText()}
      </p>
      <div>
        <button
          type="button"
          className="button"
          aria-describedby={id}
          disabled={busy || settings.xServerProgram === "" || status?.state === "started" || status?.state === "alreadyRunning"}
          onClick={() => void start()}
        >
          {t("settings.xServerStartButton")}
        </button>{" "}
        <button type="button" className="button" aria-describedby={id} disabled={busy || status?.state !== "started"} onClick={() => void stop()}>
          {t("settings.xServerStopButton")}
        </button>
      </div>
      {failure !== null && (
        <p className="field-error" role="alert">
          {failure}
        </p>
      )}
    </div>
  );
}

/** Keys unlocked until the app closes (SSH-134) and passwords typed for a server's other
 *  connections (ADR-025): how many, by server for the passwords, and "Lock keys", which forgets
 *  both at once. The core holds them; nothing of a key or a password reaches the page but these
 *  counts. */
function UnlockedKeys() {
  const { t } = useTranslation("shell");
  const [count, setCount] = useState<number | null>(null);
  const [typed, setTyped] = useState<KeptPasswordsItem[]>([]);
  const [locked, setLocked] = useState<LockedItem | null>(null);
  const id = useId();

  useEffect(() => {
    void commands.unlockedKeys().then((result) => {
      if (result.status === "ok") setCount(result.data);
    });
    void commands.typedPasswords().then((result) => {
      if (result.status === "ok") setTyped(result.data);
    });
  }, []);

  const lock = async () => {
    const result = await commands.lockKeys();
    if (result.status === "ok") {
      setLocked(result.data);
      setCount(0);
      setTyped([]);
    }
  };

  const passwords = typed.reduce((sum, server) => sum + server.passwords, 0);
  return (
    <div className="field">
      <label htmlFor={id}>{t("settings.unlockedKeys")}</label>
      <p className="field-help">{t("settings.unlockedKeysHelp", { count: count ?? 0 })}</p>
      <p className="field-help">{t("settings.typedPasswordsHelp", { count: passwords })}</p>
      {typed.length > 0 && (
        <ul className="field-help" aria-label={t("settings.typedPasswordsServers")}>
          {typed.map((server) => (
            <li key={`${server.connection.folder ?? ""}/${server.connection.id}`}>
              {t("settings.typedPasswordsServer", { name: server.name, count: server.passwords })}
            </li>
          ))}
        </ul>
      )}
      <div>
        <button
          id={id}
          type="button"
          className="button"
          disabled={count === 0 && passwords === 0}
          onClick={() => void lock()}
        >
          {t("settings.lockKeys")}
        </button>
      </div>
      {locked !== null && (
        <p className="field-help" role="status">
          {t("settings.keysLocked", { keys: locked.keys, passwords: locked.passwords })}
        </p>
      )}
    </div>
  );
}
