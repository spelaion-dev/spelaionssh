import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError, commands, events } from "../bindings";
import { errorText } from "../errorText";
import { type ForwardRun, forwardStateText, isRunning, ownerName, runningForwardText } from "../forwards";
import { shownKeys } from "../keymap";
import { QueueKeeper } from "../transfers";
import { EmptyState } from "./EmptyState";
import { Icon } from "./Icons";

/** The core's forwards, as this window shows them: listed once, then kept as the core
 *  announces every change to every window (SSH-68), with the same care as the transfers. */
export function useForwards(): readonly ForwardRun[] {
  const [list, setList] = useState<readonly ForwardRun[]>([]);
  useEffect(() => {
    let gone = false;
    const keeper = new QueueKeeper<ForwardRun>();
    const reload = () => {
      const listing = keeper.asking();
      void commands.forwardsList().then((result) => {
        if (!gone && result.status === "ok" && keeper.answered(listing, result.data)) setList(keeper.list);
      });
    };
    reload();
    const listening = events.forwardChanged.listen(({ payload }) => {
      if (keeper.changed(payload.id, payload.state) === "list") reload();
      else setList(keeper.list);
    });
    const clearing = events.forwardsCleared.listen(() => reload());
    return () => {
      gone = true;
      void listening.then((unlisten) => unlisten());
      void clearing.then((unlisten) => unlisten());
    };
  }, []);
  return list;
}

/** The forwards view of the side panel (FWD-2): each forward with what it does, its state as
 *  text (where it listens, or why it failed, in the core's words), and Stop; "Clear finished"
 *  forgets the stopped and failed ones. A connection's forwards start from its menu in the
 *  tree, with no terminal. */
export function ForwardsPanel({ forwards, onHide }: { forwards: readonly ForwardRun[]; onHide: () => void }) {
  const { t } = useTranslation("shell");
  const [problem, setProblem] = useState<string | null>(null);
  const hide = t("sidePanel.hide");
  const finished = forwards.filter((forward) => !isRunning(forward)).length;
  const run = async (call: Promise<{ status: "ok" } | { status: "error"; error: CommandError }>) => {
    const result = await call;
    setProblem(result.status === "error" ? errorText(t, "changeForward", result.error) : null);
  };
  return (
    <aside id="forwards-panel" className="sidebar" aria-labelledby="forwards-title">
      <div className="sidebar-header">
        <h2 id="forwards-title" className="sidebar-title">
          {t("forwards.title")}
        </h2>
        <button
          type="button"
          className="icon-button"
          aria-label={t("forwards.clearFinished")}
          title={t("forwards.clearFinished")}
          disabled={finished === 0}
          onClick={() => void run(commands.forwardsClearFinished())}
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
      {forwards.length === 0 ? (
        <EmptyState icon="forwards" title={t("forwards.emptyTitle")} text={t("forwards.emptyText")} />
      ) : (
        <ul className="transfers-list" aria-label={t("forwards.title")}>
          {[...forwards].reverse().map((forward) => {
            const what = runningForwardText(forward.forward);
            const state = forwardStateText(forward);
            const failed = forward.state.kind === "failed";
            const id = `forward-${forward.id}`;
            const name = ownerName(forward);
            return (
              <li key={forward.id} className="transfer" aria-labelledby={`${id}-name`} aria-describedby={`${id}-state`}>
                <div className="transfer-head">
                  <Icon name="forwards" />
                  <span id={`${id}-name`} className="transfer-name" title={name}>
                    {name}
                  </span>
                  {isRunning(forward) && (
                    <button
                      type="button"
                      className="icon-button"
                      aria-label={t("forwards.stop", { name })}
                      title={t("forwards.stop", { name })}
                      onClick={() => void run(commands.forwardStop(forward.id))}
                    >
                      <Icon name="close" />
                    </button>
                  )}
                </div>
                <p className="transfer-route">{t(what.key, { ...what.values })}</p>
                <p id={`${id}-state`} className={failed ? "transfer-state transfer-state-trouble" : "transfer-state"}>
                  {failed && <Icon name="error" />}
                  <span>{t(state.key, { ...state.values })}</span>
                </p>
              </li>
            );
          })}
        </ul>
      )}
    </aside>
  );
}
