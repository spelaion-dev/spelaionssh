import type { TFunction } from "i18next";
import { useEffect, useId, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  type ConfirmationItem,
  commands,
  events,
  type PlannedServerItem_Serialize,
  type RefusedServerItem_Serialize,
  type RunIdItem,
  type RunItem_Serialize,
  type RunOutputItem,
  type RunStateItem,
  type StartOutcome,
} from "../bindings";
import { keyText } from "../connections";
import { errorText } from "../errorText";
import {
  type Candidate,
  candidatesOf,
  inFolder,
  matchingLines,
  planRefusalText,
  rowText,
  shown,
  tickedInOrder,
} from "../runner";
import { type Snippet, valueRefusalText } from "../snippets";
import { Dialog } from "./Dialog";
import { TextField } from "./Fields";

/** Where the dialog is: choosing the servers and the line, reviewing what each server gets, or
 *  following the run. */
type Phase =
  | { readonly kind: "choose" }
  | {
      readonly kind: "review";
      readonly servers: readonly PlannedServerItem_Serialize[];
      readonly refused: readonly RefusedServerItem_Serialize[];
    }
  | { readonly kind: "results"; readonly run: RunIdItem };

/** The question of the servers that ask first: before a run, or before running one again. */
type Asking =
  | { readonly kind: "none" }
  | { readonly kind: "start"; readonly names: readonly string[] }
  | { readonly kind: "again"; readonly row: number; readonly names: readonly string[] };

/** What the dialog says, when it says something. */
type Status = { readonly kind: "none" } | { readonly kind: "said"; readonly text: string };

/** The output shown below the table: none, or row `row`'s once read. */
type Output =
  | { readonly kind: "none" }
  | { readonly kind: "loading"; readonly row: number }
  | { readonly kind: "shown"; readonly row: number; readonly output: RunOutputItem | null };

function runStateText(t: TFunction<"shell">, state: RunStateItem): string {
  switch (state) {
    case "connecting":
      return t("runner.runConnecting");
    case "running":
      return t("runner.runRunning");
    case "stopping":
      return t("runner.runStopping");
    case "ended":
      return t("runner.runEnded");
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** The command runner (SSH-139, WORK-11): one line, or a snippet, run on every server ticked,
 *  each with its own values, without a terminal each. Before anything runs it shows the line
 *  each server will get and asks; a server whose environment asks first is listed apart and
 *  asked about apart. The core plans, refuses and runs; this page only shows it. The results
 *  are let go when the dialog closes, unless saved. */
export function RunnerDialog({
  folder,
  snippets,
  onClose,
}: {
  /** The folder whose servers are ticked when it opens (`team` `null`: a personal one), or
   *  `null` for none ticked. */
  folder: { readonly team: string | null; readonly path: string } | null;
  snippets: readonly Snippet[];
  onClose: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [candidates, setCandidates] = useState<readonly Candidate[]>([]);
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set());
  const [filter, setFilter] = useState("");
  const [line, setLine] = useState("");
  const [terminal, setTerminal] = useState(false);
  const [atOnce, setAtOnce] = useState("4");
  const [timeout, setTimeoutText] = useState("60");
  const [phase, setPhase] = useState<Phase>({ kind: "choose" });
  const [asking, setAsking] = useState<Asking>({ kind: "none" });
  const [status, setStatus] = useState<Status>({ kind: "none" });
  const [run, setRun] = useState<RunItem_Serialize | null>(null);
  const [output, setOutput] = useState<Output>({ kind: "none" });
  const [search, setSearch] = useState("");
  const [savePath, setSavePath] = useState("");

  useEffect(() => {
    void commands.listConnections().then((result) => {
      if (result.status !== "ok") return;
      const now = candidatesOf(result.data.connections);
      setCandidates(now);
      if (folder) setTicked(new Set(inFolder(now, folder.team, folder.path)));
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the folder it opened on, once
  }, []);

  // The run as the core has it, read again whenever it changes.
  const runId = phase.kind === "results" ? phase.run : null;
  useEffect(() => {
    if (runId === null) return;
    let gone = false;
    const read = () =>
      void commands.runState(runId).then((result) => {
        if (!gone && result.status === "ok") setRun(result.data);
      });
    read();
    const listening = events.runChanged.listen(({ payload }) => {
      if (payload.run === runId) read();
    });
    return () => {
      gone = true;
      void listening.then((unlisten) => unlisten());
    };
  }, [runId]);

  // A row's output, read again once its command has ended or run again.
  const outputRow = output.kind === "none" ? null : output.row;
  const outputState = outputRow === null ? "" : JSON.stringify(run?.rows[outputRow]?.state ?? null);
  useEffect(() => {
    if (runId === null || outputRow === null) return;
    let gone = false;
    void commands.runOutput(runId, outputRow).then((result) => {
      if (gone) return;
      setOutput({ kind: "shown", row: outputRow, output: result.status === "ok" ? result.data : null });
    });
    return () => {
      gone = true;
    };
  }, [runId, outputRow, outputState]);

  const close = () => {
    if (runId !== null) void commands.forgetRun(runId);
    onClose();
  };

  const visible = useMemo(() => shown(candidates, filter), [candidates, filter]);
  const chosen = tickedInOrder(candidates, ticked);
  const options = () => ({
    terminal,
    atOnce: Math.max(1, Math.min(16, Number.parseInt(atOnce, 10) || 4)),
    timeoutSecs: Math.max(1, Number.parseInt(timeout, 10) || 60),
    outputKib: 1024,
  });

  const review = async () => {
    setStatus({ kind: "none" });
    const result = await commands.planRun(chosen, line);
    if (result.status === "error") {
      setStatus({ kind: "said", text: errorText(t, "run", result.error) });
    } else if (result.data.kind === "refused") {
      setStatus({ kind: "said", text: planRefusalText(t, result.data.refusal) });
    } else {
      setPhase({ kind: "review", servers: result.data.servers, refused: result.data.refused });
    }
  };

  /** What became of a start, or of running a row again. */
  const started = (outcome: StartOutcome, again: number | null) => {
    switch (outcome.kind) {
      case "started":
        setStatus({ kind: "none" });
        setPhase({ kind: "results", run: outcome.run });
        return;
      case "mustConfirmGuarded":
        setAsking(again === null ? { kind: "start", names: outcome.names } : { kind: "again", row: again, names: outcome.names });
        return;
      case "refused":
        setStatus({ kind: "said", text: planRefusalText(t, outcome.refusal) });
        if (again === null) setPhase({ kind: "choose" });
        return;
      case "notConfirmed":
      case "notNow":
        setStatus({ kind: "said", text: t("runner.notNow") });
        return;
      default: {
        const unknown: never = outcome;
        return unknown;
      }
    }
  };

  const start = async (confirmation: ConfirmationItem) => {
    const result = await commands.startRun(chosen, line, options(), confirmation);
    if (result.status === "error") setStatus({ kind: "said", text: errorText(t, "run", result.error) });
    else started(result.data, null);
  };

  const again = async (row: number, confirmation: ConfirmationItem) => {
    if (runId === null) return;
    const result = await commands.runAgain(runId, row, confirmation);
    if (result.status === "error") setStatus({ kind: "said", text: errorText(t, "run", result.error) });
    else started(result.data, row);
  };

  const save = async () => {
    if (runId === null) return;
    const result = await commands.saveRun(runId, savePath);
    const text =
      result.status === "error"
        ? errorText(t, "saveRun", result.error)
        : result.data === "saved"
          ? t("runner.saved", { path: savePath.trim() })
          : t("runner.notNow");
    setStatus({ kind: "said", text });
  };

  const tick = (key: string, on: boolean) =>
    setTicked((current) => {
      const next = new Set(current);
      if (on) next.add(key);
      else next.delete(key);
      return next;
    });

  const said = status.kind === "said" && (
    <p className="runner-status" role="status">
      {status.text}
    </p>
  );

  const body = (() => {
    switch (phase.kind) {
      case "choose":
        return (
          <>
            <p className="dialog-text">{t("runner.intro")}</p>
            <TextField id={`${id}-filter`} label={t("runner.filter")} value={filter} onChange={setFilter} autoFocus />
            <div className="runner-list-actions">
              <button
                type="button"
                className="button button-sm"
                disabled={visible.length === 0}
                onClick={() => setTicked((current) => new Set([...current, ...visible.map(({ key }) => keyText(key))]))}
              >
                {t("runner.tickShown", { count: visible.length })}
              </button>
              <button type="button" className="button button-sm" disabled={ticked.size === 0} onClick={() => setTicked(new Set())}>
                {t("runner.untickAll")}
              </button>
              <span className="runner-count">{t("runner.ticked", { count: chosen.length })}</span>
            </div>
            <ul className="runner-servers" aria-label={t("runner.servers")}>
              {candidates.length === 0 && <li className="runner-none">{t("runner.noCandidates")}</li>}
              {candidates.length > 0 && visible.length === 0 && <li className="runner-none">{t("runner.noneShown")}</li>}
              {visible.map((candidate) => {
                const key = keyText(candidate.key);
                const box = `${id}-${key}`;
                return (
                  <li key={key} className="runner-server">
                    <input
                      id={box}
                      type="checkbox"
                      className="checkbox"
                      checked={ticked.has(key)}
                      onChange={(event) => tick(key, event.target.checked)}
                    />
                    <label htmlFor={box}>
                      {candidate.name}
                      <span className="runner-detail">{candidate.detail}</span>
                    </label>
                  </li>
                );
              })}
            </ul>
            {snippets.length > 0 && (
              <div className="field">
                <label htmlFor={`${id}-snippet`}>{t("runner.snippet")}</label>
                <select
                  id={`${id}-snippet`}
                  className="input"
                  value=""
                  onChange={(event) => {
                    const snippet = snippets.find((one) => one.id === event.target.value);
                    if (snippet) setLine(snippet.line);
                  }}
                >
                  <option value="">{t("runner.snippetNone")}</option>
                  {snippets.map((snippet) => (
                    <option key={snippet.id} value={snippet.id}>
                      {snippet.name}
                    </option>
                  ))}
                </select>
              </div>
            )}
            <TextField id={`${id}-line`} label={t("runner.line")} value={line} onChange={setLine} code help={t("runner.lineHelp")} />
            <div className="runner-options">
              <div className="field field-check">
                <input id={`${id}-pty`} type="checkbox" className="checkbox" checked={terminal} onChange={(event) => setTerminal(event.target.checked)} />
                <label htmlFor={`${id}-pty`}>{t("runner.terminal")}</label>
              </div>
              <TextField id={`${id}-at-once`} label={t("runner.atOnce")} value={atOnce} onChange={setAtOnce} numeric />
              <TextField id={`${id}-timeout`} label={t("runner.timeout")} value={timeout} onChange={setTimeoutText} numeric />
            </div>
            {said}
            <div className="dialog-actions">
              <button type="button" className="button" onClick={close}>
                {t("dialog.cancel")}
              </button>
              <button
                type="button"
                className="button button-primary"
                disabled={chosen.length === 0 || line.trim() === ""}
                onClick={() => void review()}
              >
                {t("runner.review")}
              </button>
            </div>
          </>
        );
      case "review": {
        const plain = phase.servers.filter((server) => !server.guarded);
        const guarded = phase.servers.filter((server) => server.guarded);
        const list = (servers: readonly PlannedServerItem_Serialize[], label: string) => (
          <ul className="snippet-preview" aria-label={label}>
            {servers.map((server) => (
              <li key={keyText(server.key)} className="snippet-preview-item">
                <span className="snippet-preview-session">{server.name}</span>
                <pre className="paste-preview snippet-preview-line">{server.line}</pre>
              </li>
            ))}
          </ul>
        );
        return (
          <>
            <p className="dialog-text">{t("runner.reviewIntro", { count: phase.servers.length })}</p>
            {plain.length > 0 && (
              <>
                <h4 className="snippet-preview-title">{t("runner.reviewServers")}</h4>
                {list(plain, t("runner.reviewServers"))}
              </>
            )}
            {guarded.length > 0 && (
              <>
                <h4 className="snippet-preview-title runner-guarded-title">{t("runner.reviewGuarded")}</h4>
                {list(guarded, t("runner.reviewGuarded"))}
              </>
            )}
            {phase.refused.length > 0 && (
              <>
                <h4 className="snippet-preview-title">{t("runner.reviewRefused")}</h4>
                <ul className="snippet-preview" aria-label={t("runner.reviewRefused")}>
                  {phase.refused.map((server) => (
                    <li key={keyText(server.key)} className="snippet-preview-item">
                      <span className="snippet-preview-session">{server.name}</span>
                      <p className="field-error" data-refused>
                        {valueRefusalText(t, server.name, server.field, server.reason)}
                      </p>
                    </li>
                  ))}
                </ul>
              </>
            )}
            {said}
            <div className="dialog-actions">
              <button type="button" className="button" onClick={() => setPhase({ kind: "choose" })}>
                {t("runner.back")}
              </button>
              <button
                type="button"
                className="button button-primary"
                data-autofocus
                disabled={phase.servers.length === 0}
                onClick={() => void start("servers")}
              >
                {t("runner.run", { count: phase.servers.length })}
              </button>
            </div>
          </>
        );
      }
      case "results": {
        const running = run !== null && run.state !== "ended";
        const shownOutput = output.kind === "shown" ? output : null;
        const lines = shownOutput?.output ? matchingLines(shownOutput.output.stdout, search) : [];
        return (
          <>
            <p className="runner-line">
              <span className="runner-detail">{t("runner.command")}</span> <code>{run?.line ?? ""}</code>
            </p>
            <p className="runner-count" role="status">
              {run === null ? t("runner.loading") : runStateText(t, run.state)}
            </p>
            <div className="runner-table-wrap">
              <table className="review-table runner-table">
                <thead>
                  <tr>
                    <th scope="col">{t("runner.server")}</th>
                    <th scope="col">{t("runner.state")}</th>
                    <th scope="col">{t("runner.exit")}</th>
                    <th scope="col">{t("runner.took")}</th>
                    <th scope="col">{t("runner.actions")}</th>
                  </tr>
                </thead>
                <tbody>
                  {run?.rows.map((row, index) => {
                    const text = rowText(t, row.state);
                    const selected = output.kind !== "none" && output.row === index;
                    return (
                      <tr key={keyText(row.server.key)} className="runner-row" data-selected={selected || undefined} data-failed={text.failed || undefined}>
                        <td className="runner-name">{row.server.name}</td>
                        <td className="runner-state">{text.state}</td>
                        <td>{text.exit}</td>
                        <td>{text.took}</td>
                        <td className="runner-row-actions">
                          <button
                            type="button"
                            className="button button-sm"
                            disabled={row.state.state !== "finished"}
                            onClick={() => {
                              setSearch("");
                              setOutput({ kind: "loading", row: index });
                            }}
                          >
                            {t("runner.showOutput")}
                          </button>
                          <button type="button" className="button button-sm" disabled={running} onClick={() => void again(index, "servers")}>
                            {t("runner.again")}
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
            {output.kind !== "none" && run?.rows[output.row] && (
              <section className="runner-output" aria-label={t("runner.outputOf", { server: run.rows[output.row]?.server.name ?? "" })}>
                <h4 className="snippet-preview-title">{t("runner.outputOf", { server: run.rows[output.row]?.server.name ?? "" })}</h4>
                <TextField id={`${id}-search`} label={t("runner.search")} value={search} onChange={setSearch} />
                {output.kind === "loading" && <p className="field-help">{t("runner.loading")}</p>}
                {shownOutput && shownOutput.output === null && <p className="field-help">{t("runner.noOutput")}</p>}
                {shownOutput?.output && (
                  <>
                    <pre className="paste-preview runner-output-text">
                      {search === "" ? shownOutput.output.stdout : lines.map(({ n, line }) => `${n}: ${line}`).join("\n")}
                    </pre>
                    {search !== "" && <p className="field-help">{t("runner.matches", { count: lines.length })}</p>}
                    {shownOutput.output.stderr !== "" && (
                      <>
                        <h4 className="snippet-preview-title">{t("runner.errorOutput")}</h4>
                        <pre className="paste-preview runner-output-text">{shownOutput.output.stderr}</pre>
                      </>
                    )}
                    {shownOutput.output.truncated && <p className="field-help">{t("runner.cutHelp")}</p>}
                  </>
                )}
              </section>
            )}
            <div className="runner-save">
              <TextField id={`${id}-save`} label={t("runner.savePath")} value={savePath} onChange={setSavePath} help={t("runner.saveHelp")} />
              <button type="button" className="button" disabled={running || savePath.trim() === ""} onClick={() => void save()}>
                {t("runner.save")}
              </button>
            </div>
            {said}
            <div className="dialog-actions">
              {running && (
                <button
                  type="button"
                  className="button button-danger"
                  disabled={run?.state === "stopping"}
                  onClick={() => runId !== null && void commands.stopRun(runId)}
                >
                  {t("runner.stop")}
                </button>
              )}
              <button type="button" className="button" data-autofocus onClick={close}>
                {t("runner.close")}
              </button>
            </div>
          </>
        );
      }
      default: {
        const unknown: never = phase;
        return unknown;
      }
    }
  })();

  return (
    <Dialog title={t("runner.title")} size="lg" onCancel={close}>
      {body}
      {asking.kind !== "none" && (
        <Dialog title={t("runner.guardedTitle")} size="md" onCancel={() => setAsking({ kind: "none" })}>
          <p className="dialog-text">{t("runner.guardedBody", { names: asking.names.join(", ") })}</p>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setAsking({ kind: "none" })}>
              {t("dialog.cancel")}
            </button>
            <button
              type="button"
              className="button button-danger"
              onClick={() => {
                const now = asking;
                setAsking({ kind: "none" });
                if (now.kind === "start") void start("serversAndGuarded");
                else if (now.kind === "again") void again(now.row, "serversAndGuarded");
              }}
            >
              {t("runner.guardedConfirm")}
            </button>
          </div>
        </Dialog>
      )}
    </Dialog>
  );
}
