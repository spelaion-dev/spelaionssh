import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError, commands, events, type SyncProblemItem } from "../bindings";
import { errorText } from "../errorText";
import { shownKeys } from "../keymap";
import { actions, baseName, hasProblems, isFinished, problemText, progress, QueueKeeper, stateText, type Transfer } from "../transfers";
import { EmptyState } from "./EmptyState";
import { Icon } from "./Icons";

/** The core's transfer queue, as this window shows it: listed once, then kept as the core
 *  announces every change to every window (SSH-55). A transfer this window has not listed yet
 *  lists the queue again; only the answer to the latest listing is kept, and the changes that
 *  arrived while it was out are applied to it again, in order, so an answer never brings back
 *  an older state. */
export function useTransfers(): readonly Transfer[] {
  const [list, setList] = useState<readonly Transfer[]>([]);
  useEffect(() => {
    let gone = false;
    const keeper = new QueueKeeper();
    const reload = () => {
      const listing = keeper.asking();
      void commands.transfersList().then((result) => {
        if (!gone && result.status === "ok" && keeper.answered(listing, result.data)) setList(keeper.list);
      });
    };
    reload();
    const listening = events.transferChanged.listen(({ payload }) => {
      if (keeper.changed(payload.id, payload.state) === "list") reload();
      else setList(keeper.list);
    });
    // Clearing in any window forgets the finished ones everywhere.
    const clearing = events.transfersCleared.listen(() => reload());
    return () => {
      gone = true;
      void listening.then((unlisten) => unlisten());
      void clearing.then((unlisten) => unlisten());
    };
  }, []);
  return list;
}

/** The transfers view of the side panel (FILE-4): each job with its state as text, its
 *  progress when it is known, its speed, and pause, resume, retry and cancel as the core allows;
 *  "Clear finished" forgets the done, failed and cancelled ones. Every window shows the same
 *  queue, so a transfer started in one is cancelled from another. */
export function TransfersPanel({ transfers, onHide }: { transfers: readonly Transfer[]; onHide: () => void }) {
  const { t, i18n } = useTranslation("shell");
  const [problem, setProblem] = useState<string | null>(null);
  const hide = t("sidePanel.hide");
  const finished = transfers.filter((transfer) => isFinished(transfer.state)).length;
  const run = async (call: Promise<{ status: "ok" } | { status: "error"; error: CommandError }>) => {
    const result = await call;
    setProblem(result.status === "error" ? errorText(t, "changeTransfer", result.error) : null);
  };
  return (
    <aside id="transfers-panel" className="sidebar" aria-labelledby="transfers-title">
      <div className="sidebar-header">
        <h2 id="transfers-title" className="sidebar-title">
          {t("views.transfers")}
        </h2>
        <button
          type="button"
          className="icon-button"
          aria-label={t("transfers.clearFinished")}
          title={t("transfers.clearFinished")}
          disabled={finished === 0}
          onClick={() => void run(commands.transfersClearFinished())}
        >
          <Icon name="remove" />
        </button>
        <button
          type="button"
          className="icon-button"
          aria-label={hide}
          title={shownKeys("toggle_side_panel") === "" ? hide : t("withShortcut", { label: hide, shortcut: shownKeys("toggle_side_panel") })}
          onClick={onHide}
        >
          <Icon name="hideSidePanel" />
        </button>
      </div>
      {problem !== null && (
        <p className="transfers-problem" role="alert">
          <Icon name="error" />
          <span>{problem}</span>
        </p>
      )}
      {transfers.length === 0 ? (
        <EmptyState icon="transfers" title={t("transfers.emptyTitle")} text={t("transfers.emptyText")} />
      ) : (
        <ul className="transfers-list" aria-label={t("views.transfers")}>
          {[...transfers].reverse().map((transfer) => {
            const folder = baseName(transfer.remote);
            const name = transfer.sync ? t("transfers.syncName", { name: folder }) : folder;
            const text = stateText(transfer.state, i18n.language);
            const done = progress(transfer.state);
            const can = actions(transfer.state);
            const trouble = transfer.state.kind === "failed";
            const id = `transfer-${transfer.id}`;
            return (
              <li key={transfer.id} className="transfer" aria-labelledby={`${id}-name`} aria-describedby={`${id}-state`}>
                <div className="transfer-head">
                  <Icon name={transfer.direction === "download" ? "download" : "upload"} />
                  <span id={`${id}-name`} className="transfer-name" title={name}>
                    {name}
                  </span>
                  {can.pause && (
                    <button
                      type="button"
                      className="icon-button"
                      aria-label={t("transfers.pause", { name })}
                      title={t("transfers.pause", { name })}
                      onClick={() => void run(commands.transferPause(transfer.id))}
                    >
                      <Icon name="pause" />
                    </button>
                  )}
                  {(can.resume || can.retry) && (
                    <button
                      type="button"
                      className="icon-button"
                      aria-label={t(can.retry ? "transfers.retry" : "transfers.resume", { name })}
                      title={t(can.retry ? "transfers.retry" : "transfers.resume", { name })}
                      onClick={() => void run(commands.transferResume(transfer.id))}
                    >
                      <Icon name={can.retry ? "retry" : "play"} />
                    </button>
                  )}
                  {can.cancel && (
                    <button
                      type="button"
                      className="icon-button"
                      aria-label={t("transfers.cancel", { name })}
                      title={t("transfers.cancel", { name })}
                      onClick={() => void run(commands.transferCancel(transfer.id))}
                    >
                      <Icon name="close" />
                    </button>
                  )}
                </div>
                <p className="transfer-route" title={`${transfer.remote} → ${transfer.local}`}>
                  {t(transfer.direction === "download" ? "transfers.downloadRoute" : "transfers.uploadRoute", {
                    server: transfer.connection.id,
                    remote: transfer.remote,
                    local: transfer.local,
                  })}
                </p>
                {done !== null && !isFinished(transfer.state) && (
                  <progress className="transfer-progress" max={1} value={done} aria-hidden="true" />
                )}
                <p id={`${id}-state`} className={trouble ? "transfer-state transfer-state-trouble" : "transfer-state"}>
                  {trouble && <Icon name="error" />}
                  <span>{t(text.key, { ...text.values })}</span>
                </p>
                {hasProblems(transfer.state) && <SyncProblems id={transfer.id} />}
              </li>
            );
          })}
        </ul>
      )}
    </aside>
  );
}

/** The entries a synchronisation did not do as listed (FILE-11), asked of the core when shown. */
function SyncProblems({ id }: { id: number }) {
  const { t } = useTranslation("shell");
  const [problems, setProblems] = useState<readonly SyncProblemItem[] | null>(null);
  const toggle = async () => {
    if (problems !== null) {
      setProblems(null);
      return;
    }
    const result = await commands.transferSyncProblems(id);
    if (result.status === "ok") setProblems(result.data);
  };
  return (
    <>
      <button type="button" className="button transfer-problems-button" aria-expanded={problems !== null} onClick={() => void toggle()}>
        {t(problems === null ? "transfers.showProblems" : "transfers.hideProblems")}
      </button>
      {problems !== null && (
        <ul className="transfer-problems" aria-label={t("transfers.problems")}>
          {problems.map((problem) => {
            const text = problemText(problem);
            return <li key={problem.path}>{t(text.key, { ...text.values })}</li>;
          })}
        </ul>
      )}
    </>
  );
}
