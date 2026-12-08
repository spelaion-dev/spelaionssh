import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError, commands, events } from "../bindings";
import { errorText } from "../errorText";
import { type ForwardRun, forwardStateText, isRunning, ownerName, runningForwardText } from "../forwards";
import { isToolRunning, type ToolRun, toolName, toolOfForward, toolStateText } from "../tools";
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

/** The core's started tools (SSH-128), as this window shows them: listed once, then kept as the
 *  core announces every change to every window. */
export function useTools(): readonly ToolRun[] {
  const [list, setList] = useState<readonly ToolRun[]>([]);
  useEffect(() => {
    let gone = false;
    const keeper = new QueueKeeper<ToolRun>();
    const reload = () => {
      const listing = keeper.asking();
      void commands.toolsList().then((result) => {
        if (!gone && result.status === "ok" && keeper.answered(listing, result.data)) setList(keeper.list);
      });
    };
    reload();
    const listening = events.toolChanged.listen(({ payload }) => {
      if (keeper.changed(payload.id, payload.state) === "list") reload();
      else setList(keeper.list);
    });
    const clearing = events.toolsCleared.listen(() => reload());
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
export function ForwardsPanel({ forwards, tools, onHide }: { forwards: readonly ForwardRun[]; tools: readonly ToolRun[]; onHide: () => void }) {
  const { t } = useTranslation("shell");
  const [problem, setProblem] = useState<string | null>(null);
  const hide = t("sidePanel.hide");
  const finished = forwards.filter((forward) => !isRunning(forward)).length + tools.filter((tool) => !isToolRunning(tool)).length;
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
          onClick={() => {
            void run(commands.forwardsClearFinished());
            void run(commands.toolsClearFinished());
          }}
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
      {tools.length > 0 && (
        <>
          <h3 className="tools-section">{t("tools.started")}</h3>
          <ul className="transfers-list tools-list" aria-label={t("tools.started")}>
            {[...tools].reverse().map((tool) => {
              const id = `tool-${tool.id}`;
              const named = toolName(tool.tool, true);
              const label = t("tools.runLabel", { server: tool.key.id, tool: t(named.key, { ...named.values }) });
              const state = toolStateText(tool, forwards);
              const failed = tool.state.kind === "failed";
              return (
                <li key={tool.id} className="transfer" aria-labelledby={`${id}-name`} aria-describedby={`${id}-state`}>
                  <div className="transfer-head">
                    <Icon name="tool" />
                    <span id={`${id}-name`} className="transfer-name" title={label}>
                      {label}
                    </span>
                    {isToolRunning(tool) && (
                      <button
                        type="button"
                        className="icon-button"
                        aria-label={t("tools.stop", { name: label })}
                        title={t("tools.stop", { name: label })}
                        onClick={() => void run(commands.toolStop(tool.id))}
                      >
                        <Icon name="close" />
                      </button>
                    )}
                  </div>
                  <p id={`${id}-state`} className={failed ? "transfer-state transfer-state-trouble" : "transfer-state"}>
                    {failed && <Icon name="error" />}
                    <span>{t(state.key, { ...state.values })}</span>
                  </p>
                </li>
              );
            })}
          </ul>
        </>
      )}
      {forwards.length === 0 && tools.length === 0 ? (
        <EmptyState icon="forwards" title={t("forwards.emptyTitle")} text={t("forwards.emptyText")} />
      ) : forwards.length === 0 ? null : (
        <ul className="transfers-list" aria-label={t("forwards.title")}>
          {[...forwards].reverse().map((forward) => {
            const what = runningForwardText(forward.forward);
            const state = forwardStateText(forward);
            const failed = forward.state.kind === "failed";
            const id = `forward-${forward.id}`;
            const name = ownerName(forward);
            const carries = toolOfForward(forward, tools);
            const carried = carries === null ? null : toolName(carries.tool, true);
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
                {carried !== null && <p className="transfer-route">{t("tools.forwardFor", { tool: t(carried.key, { ...carried.values }) })}</p>}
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
