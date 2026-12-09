import { useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ToolsPageItem_Serialize } from "../bindings";
import { commands } from "../bindings";
import { errorText } from "../errorText";
import { problemText } from "../problems";
import { EMPTY_OWN_TOOL, type OwnToolProblem, type OwnToolRow, ownToolRowOf, ownToolsOf, setupText, toolName } from "../tools";
import { TextField } from "./Fields";
import { Icon } from "./Icons";

type State =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly page: ToolsPageItem_Serialize }
  | { readonly kind: "failed"; readonly message: string };

/** Settings' Tools (SSH-128, ADR-018): the person's own tools, written to their
 *  `ssh/tools.toml` by the configuration, which checks them as it loads them; and the tools the
 *  app brings, with what each starts on this system and whether it is here. Only the person
 *  chooses a program: a server, a team folder's included, names these tools and never defines
 *  one. */
export function ToolsPage() {
  const { t } = useTranslation("shell");
  const id = useId();
  const [state, setState] = useState<State>({ kind: "loading" });
  const [rows, setRows] = useState<readonly OwnToolRow[]>([]);
  const [saved, setSaved] = useState<readonly OwnToolRow[]>([]);
  const [problem, setProblem] = useState<OwnToolProblem | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const reload = useCallback(async () => {
    const result = await commands.toolsPage();
    if (result.status === "ok") {
      const own = result.data.own.map(ownToolRowOf);
      setState({ kind: "loaded", page: result.data });
      setRows(own);
      setSaved(own);
    } else {
      setState({ kind: "failed", message: errorText(t, "readTools", result.error) });
    }
  }, [t]);
  useEffect(() => {
    void reload();
  }, [reload]);

  if (state.kind === "loading") return <p className="field-help">{t("tools.loading")}</p>;
  if (state.kind === "failed") {
    return (
      <p className="settings-banner" role="alert">
        <Icon name="error" />
        <span>{state.message}</span>
      </p>
    );
  }
  const { page } = state;
  const changed = JSON.stringify(rows) !== JSON.stringify(saved);
  const change = (index: number, next: Partial<OwnToolRow>) => {
    setRows(rows.map((row, i) => (i === index ? { ...row, ...next } : row)));
    setProblem(null);
  };
  const save = async () => {
    const checked = ownToolsOf(rows);
    if ("problem" in checked) {
      setProblem(checked.problem);
      return;
    }
    setSaving(true);
    const result = await commands.saveTools(checked.ok);
    setSaving(false);
    if (result.status === "error") {
      setFailure(errorText(t, "saveTools", result.error));
      return;
    }
    setFailure(null);
    await reload();
  };
  const rowError = (index: number, field: OwnToolProblem["field"]) => {
    if (problem === null || problem.row !== index) return null;
    if (problem.field === "duplicate" && field === "name") return t("tools.duplicate");
    if (problem.field !== field) return null;
    switch (field) {
      case "name":
        return t("tools.nameInvalid");
      case "program":
        return t("tools.programRequired");
      case "port":
        return t("tools.invalid");
      case "timeLimit":
        return t("tools.timeLimitInvalid");
      case "duplicate":
        return null;
      default: {
        const unknown: never = field;
        return unknown;
      }
    }
  };

  return (
    <div className="agents">
      <p className="field-help">{t("tools.intro")}</p>
      <p className="settings-banner agents-boundary" role="note">
        <Icon name="info" />
        <span>{t("tools.boundary")}</span>
      </p>
      {page.problem !== null && (
        <p className="settings-banner" role="alert">
          <Icon name="error" />
          <span>{t("tools.fileProblem", { detail: problemText(t, page.problem) })}</span>
        </p>
      )}
      <section className="host-group" aria-labelledby={`${id}-own`}>
        <h4 id={`${id}-own`} className="host-group-title">
          {t("tools.ownTitle")}
        </h4>
        {rows.length === 0 && <p className="field-help">{t("tools.noneOwn")}</p>}
        {rows.map((row, index) => (
          <fieldset key={index} className="tool-own" aria-label={t("tools.ownNumber", { number: index + 1 })}>
            <div className="list-row forward-row">
              <TextField
                id={`${id}-name-${index}`}
                label={t("tools.name")}
                value={row.name}
                onChange={(value) => change(index, { name: value })}
                error={rowError(index, "name")}
                code
              />
              <TextField
                className="field field-grow"
                id={`${id}-program-${index}`}
                label={t("tools.program")}
                value={row.program}
                onChange={(value) => change(index, { program: value })}
                error={rowError(index, "program")}
                help={t("tools.programHelp")}
                code
              />
              <TextField
                className="field field-port"
                id={`${id}-port-${index}`}
                label={t("tools.port")}
                value={row.port}
                onChange={(value) => change(index, { port: value })}
                error={rowError(index, "port")}
                numeric
                code
              />
              <TextField
                className="field field-port"
                id={`${id}-time-${index}`}
                label={t("tools.timeLimit")}
                value={row.timeLimit}
                placeholder="60"
                onChange={(value) => change(index, { timeLimit: value })}
                error={rowError(index, "timeLimit")}
                numeric
              />
              <button
                type="button"
                className="icon-button"
                aria-label={t("tools.removeOwn", { number: index + 1 })}
                title={t("tools.removeOwn", { number: index + 1 })}
                onClick={() => {
                  setRows(rows.filter((_, i) => i !== index));
                  setProblem(null);
                }}
              >
                <Icon name="remove" />
              </button>
            </div>
            <div className="field">
              <label htmlFor={`${id}-args-${index}`}>{t("tools.args")}</label>
              <textarea
                id={`${id}-args-${index}`}
                className="input input-code tool-args"
                spellCheck={false}
                value={row.args}
                onChange={(event) => change(index, { args: event.target.value })}
                aria-describedby={`${id}-args-help-${index}`}
              />
              <p id={`${id}-args-help-${index}`} className="field-help">
                {t("tools.argsHelp")}
              </p>
            </div>
          </fieldset>
        ))}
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
              setRows([...rows, EMPTY_OWN_TOOL]);
              setProblem(null);
            }}
          >
            <Icon name="add" />
            {t("tools.addOwn")}
          </button>
          <button type="button" className="button button-primary" disabled={!changed || saving} onClick={() => void save()}>
            {t("tools.save")}
          </button>
        </div>
      </section>
      <section className="host-group" aria-labelledby={`${id}-all`}>
        <h4 id={`${id}-all`} className="host-group-title">
          {t("tools.all")}
        </h4>
        <ul className="host-list">
          {page.all.map((tool) => {
            const named = toolName(tool.name, tool.builtIn);
            const missing = setupText(tool.setup);
            return (
              <li key={tool.name} className="host-row">
                <span className="host-text">
                  <span className="tool-title">
                    {t(tool.builtIn ? "tools.whoseApp" : "tools.whoseOwn", { tool: t(named.key, { ...named.values }) })}
                  </span>
                  <code className="host-key">{[tool.program, ...tool.args].join(" ")}</code>
                  {missing === null ? (
                    <span className="host-where">{t("tools.ready")}</span>
                  ) : (
                    <span className="host-problem">
                      <Icon name="error" />
                      <span>{t(missing.key, { ...missing.values })}</span>
                    </span>
                  )}
                </span>
              </li>
            );
          })}
        </ul>
      </section>
      <section className="host-group" aria-labelledby={`${id}-windows`}>
        <h4 id={`${id}-windows`} className="host-group-title">
          {t("tools.windowsTitle")}
        </h4>
        <p className="field-help">{t("tools.windowsSsh")}</p>
        <p className="field-help">{t("tools.windowsTool")}</p>
        <code className="host-key">{t("tools.windowsExample")}</code>
      </section>
    </div>
  );
}
