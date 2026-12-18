import { useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type SnippetImportItem, type SnippetLibrary_Serialize } from "../bindings";
import { errorText } from "../errorText";
import { type CommandId, keysText, onMac } from "../keymap";
import { problemText } from "../problems";
import { draftOf, EMPTY_SNIPPET, type FormProblem, formOf, type KeysProblem, matching, type SnippetForm } from "../snippets";
import { Dialog } from "./Dialog";
import { TextField } from "./Fields";
import { Icon } from "./Icons";

type State =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly library: SnippetLibrary_Serialize }
  | { readonly kind: "failed"; readonly message: string };

/** The snippet being edited: a new one, or the one of that id. */
type Editing = { readonly id: string | null; readonly form: SnippetForm } | null;

/** Settings' Snippets (SSH-73, WORK-9): the person's saved lines, one file each under
 *  `ssh/snippets/`, searched by name; each added, changed or deleted here, given keys and a
 *  button above the terminal, and the whole library exported to a file and imported from one.
 *  The configuration checks every line as it saves it; a file that does not load is named
 *  with why, beside the rest. `commandKeys` are the commands' keys now, which a snippet never
 *  takes. */
export function SnippetsPage({
  commandKeys,
  onChanged,
}: {
  commandKeys: ReadonlyMap<CommandId, string>;
  /** Tells the window the library changed, for its palette, keys and buttons. */
  onChanged: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [state, setState] = useState<State>({ kind: "loading" });
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<Editing>(null);
  const [problem, setProblem] = useState<FormProblem | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<{ readonly id: string; readonly name: string } | null>(null);
  const [path, setPath] = useState("");
  const [moved, setMoved] = useState<string | null>(null);
  const [imported, setImported] = useState<readonly SnippetImportItem[]>([]);

  const reload = useCallback(async () => {
    const result = await commands.listSnippets();
    setState(result.status === "ok" ? { kind: "loaded", library: result.data } : { kind: "failed", message: errorText(t, "readSnippets", result.error) });
  }, [t]);
  useEffect(() => {
    void reload();
  }, [reload]);

  if (state.kind === "loading") return <p className="field-help">{t("snippets.loading")}</p>;
  if (state.kind === "failed") {
    return (
      <p className="settings-banner" role="alert">
        <Icon name="error" />
        <span>{state.message}</span>
      </p>
    );
  }
  const { library } = state;
  const changed = async () => {
    await reload();
    onChanged();
  };

  const keysProblemText = (taken: KeysProblem): string => {
    switch (taken.kind) {
      case "invalid":
        return t("snippets.keysInvalid");
      case "reserved":
        return t("snippets.keysReserved");
      case "command":
        return t("snippets.keysCommand", { command: t(`palette.commands.${taken.command}`) });
      case "snippet":
        return t("snippets.keysSnippet", { name: taken.name });
      default: {
        const unknown: never = taken;
        return unknown;
      }
    }
  };
  const fieldError = (field: FormProblem["field"]): string | null => {
    if (problem === null || problem.field !== field) return null;
    switch (problem.field) {
      case "name":
        return t("snippets.nameRequired");
      case "line":
        switch (problem.why) {
          case "empty":
            return t("snippets.lineRequired");
          case "lineBreak":
            return t("snippets.lineBreak");
          case "unclosed":
            return t("snippets.lineUnclosed");
          case "unknown":
            return t("snippets.lineUnknown", { variable: `\${${problem.variable}}`, written: `$\${${problem.variable}}` });
          default: {
            const unknown: never = problem;
            return unknown;
          }
        }
      case "keys":
        return keysProblemText(problem.problem);
      default: {
        const unknown: never = problem;
        return unknown;
      }
    }
  };

  const save = async () => {
    if (editing === null) return;
    const checked = draftOf(editing.form, commandKeys, library.snippets, editing.id);
    if ("problem" in checked) {
      setProblem(checked.problem);
      return;
    }
    const result = await commands.saveSnippet(editing.id, checked.ok);
    if (result.status === "error") {
      setFailure(errorText(t, "saveSnippet", result.error));
      return;
    }
    setFailure(null);
    setEditing(null);
    await changed();
  };
  const set = <K extends keyof SnippetForm>(field: K, value: SnippetForm[K]) => {
    if (editing === null) return;
    setEditing({ ...editing, form: { ...editing.form, [field]: value } });
    setProblem(null);
  };

  const exportAll = async () => {
    const result = await commands.exportSnippets(path);
    setImported([]);
    setMoved(result.status === "ok" ? t("snippets.exported", { count: result.data }) : errorText(t, "exportSnippets", result.error));
  };
  const importAll = async () => {
    const result = await commands.importSnippets(path);
    if (result.status === "error") {
      setImported([]);
      setMoved(errorText(t, "importSnippets", result.error));
      return;
    }
    setMoved(null);
    setImported(result.data);
    await changed();
  };
  const importText = (item: SnippetImportItem): string => {
    switch (item.kind) {
      case "imported":
        return t("snippets.importedOne", { id: item.id });
      case "exists":
        return t("snippets.existsOne", { id: item.id });
      case "refused":
        return t("snippets.refusedOne", { id: item.id, reason: item.reason });
      default: {
        const unknown: never = item;
        return unknown;
      }
    }
  };

  const shown = matching(library.snippets, query);
  const shownTeam = matching(library.team, query);
  return (
    <div className="agents">
      <p className="field-help">{t("snippets.intro", { folder: library.folder })}</p>
      <p className="settings-banner agents-boundary" role="note">
        <Icon name="info" />
        <span>{t("snippets.variables")}</span>
      </p>
      {library.problems.map((item) => (
        <p key={`${item.file}-${item.line ?? 0}`} className="settings-banner" role="alert">
          <Icon name="error" />
          <span>{t("snippets.fileProblem", { detail: problemText(t, item) })}</span>
        </p>
      ))}
      {editing !== null && (
        <fieldset className="tool-own" aria-label={editing.id === null ? t("snippets.new") : t("snippets.editing", { name: editing.form.name })}>
          <TextField id={`${id}-name`} label={t("snippets.name")} value={editing.form.name} onChange={(value) => set("name", value)} error={fieldError("name")} autoFocus />
          <TextField id={`${id}-description`} label={t("snippets.description")} value={editing.form.description} onChange={(value) => set("description", value)} />
          <TextField
            id={`${id}-line`}
            label={t("snippets.line")}
            value={editing.form.line}
            onChange={(value) => set("line", value)}
            error={fieldError("line")}
            help={t("snippets.lineHelp")}
            code
          />
          <TextField
            id={`${id}-keys`}
            label={t("snippets.keys")}
            value={editing.form.keys}
            placeholder={t("snippets.keysPlaceholder")}
            onChange={(value) => set("keys", value)}
            error={fieldError("keys")}
            help={t("snippets.keysHelp")}
            code
          />
          <div className="field field-check">
            <input id={`${id}-button`} type="checkbox" className="checkbox" checked={editing.form.button} onChange={(event) => set("button", event.target.checked)} />
            <label htmlFor={`${id}-button`}>{t("snippets.button")}</label>
          </div>
          {failure !== null && (
            <p className="settings-banner" role="alert">
              <Icon name="error" />
              <span>{failure}</span>
            </p>
          )}
          <div className="tool-actions">
            <button
              type="button"
              className="button"
              onClick={() => {
                setEditing(null);
                setProblem(null);
                setFailure(null);
              }}
            >
              {t("dialog.cancel")}
            </button>
            <button type="button" className="button button-primary" onClick={() => void save()}>
              {t("snippets.save")}
            </button>
          </div>
        </fieldset>
      )}
      <section className="host-group" aria-labelledby={`${id}-library`}>
        <h4 id={`${id}-library`} className="host-group-title">
          {t("snippets.library")}
        </h4>
        <div className="list-row">
          <TextField className="field field-grow" id={`${id}-search`} label={t("snippets.search")} value={query} onChange={setQuery} />
          <button
            type="button"
            className="button snippet-add"
            disabled={editing !== null}
            onClick={() => {
              setEditing({ id: null, form: EMPTY_SNIPPET });
              setProblem(null);
            }}
          >
            <Icon name="add" />
            {t("snippets.add")}
          </button>
        </div>
        {library.snippets.length === 0 && <p className="field-help">{t("snippets.none")}</p>}
        {library.snippets.length > 0 && shown.length === 0 && <p className="field-help">{t("snippets.noneFound")}</p>}
        <ul className="host-list">
          {shown.map((snippet) => (
            <li key={snippet.id} className="host-row">
              <span className="host-text">
                <span className="tool-title snippet-title">
                  {snippet.name}
                  {snippet.keys && <span className="palette-keys">{keysText(snippet.keys, onMac())}</span>}
                  {snippet.button && <span className="host-where">{t("snippets.pinned")}</span>}
                </span>
                <code className="host-key">{snippet.line}</code>
                {snippet.description && <span className="host-where">{snippet.description}</span>}
              </span>
              <button
                type="button"
                className="button"
                aria-label={t("snippets.edit", { name: snippet.name })}
                disabled={editing !== null}
                onClick={() => {
                  setEditing({ id: snippet.id, form: formOf(snippet) });
                  setProblem(null);
                }}
              >
                {t("snippets.editShort")}
              </button>
              <button
                type="button"
                className="icon-button"
                aria-label={t("snippets.delete", { name: snippet.name })}
                title={t("snippets.delete", { name: snippet.name })}
                onClick={() => setDeleting({ id: snippet.id, name: snippet.name })}
              >
                <Icon name="remove" />
              </button>
            </li>
          ))}
        </ul>
      </section>
      {library.team.length > 0 && (
        <section className="host-group" aria-labelledby={`${id}-team`}>
          <h4 id={`${id}-team`} className="host-group-title">
            {t("snippets.teamTitle")}
          </h4>
          <p className="field-help">{t("snippets.teamIntro")}</p>
          {shownTeam.length === 0 && <p className="field-help">{t("snippets.noneFound")}</p>}
          <ul className="host-list">
            {shownTeam.map((snippet) => (
              <li key={`${snippet.folder}:${snippet.id}`} className="host-row">
                <span className="host-text">
                  <span className="tool-title snippet-title">
                    {snippet.name}
                    <span className="host-where">{snippet.folderName}</span>
                  </span>
                  <code className="host-key">{snippet.line}</code>
                  {snippet.description && <span className="host-where">{snippet.description}</span>}
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}
      <section className="host-group" aria-labelledby={`${id}-file`}>
        <h4 id={`${id}-file`} className="host-group-title">
          {t("snippets.fileTitle")}
        </h4>
        <TextField id={`${id}-path`} label={t("snippets.path")} value={path} onChange={setPath} help={t("snippets.pathHelp")} code />
        <div className="tool-actions">
          <button type="button" className="button" disabled={path.trim() === ""} onClick={() => void exportAll()}>
            {t("snippets.export")}
          </button>
          <button type="button" className="button" disabled={path.trim() === ""} onClick={() => void importAll()}>
            {t("snippets.import")}
          </button>
        </div>
        {moved !== null && (
          <p className="field-help" role="status">
            {moved}
          </p>
        )}
        {imported.length > 0 && (
          <ul className="host-list" aria-label={t("snippets.importReport")}>
            {imported.map((item) => (
              <li key={item.id} className="host-row">
                <span className="host-text">{importText(item)}</span>
              </li>
            ))}
          </ul>
        )}
      </section>
      {deleting !== null && (
        <Dialog title={t("snippets.deleteTitle")} size="sm" onCancel={() => setDeleting(null)}>
          <p className="dialog-text">{t("snippets.deleteBody", { name: deleting.name })}</p>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setDeleting(null)}>
              {t("dialog.cancel")}
            </button>
            <button
              type="button"
              className="button button-danger"
              onClick={() => {
                const { id: gone } = deleting;
                setDeleting(null);
                void commands.deleteSnippet(gone).then(async (result) => {
                  if (result.status === "error") setFailure(errorText(t, "deleteSnippet", result.error));
                  await changed();
                });
              }}
            >
              {t("snippets.deleteConfirm")}
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}
