import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { CheckStepItem, CommandError } from "../bindings";
import { commands } from "../bindings";
import { checkStepText } from "../connections";
import { errorText } from "../errorText";
import { sayText } from "../sessionState";
import { Icon } from "./Icons";

/** A connection test as the page knows it: what the core reported, never assumed. */
export type CheckState =
  | { readonly kind: "idle" }
  | { readonly kind: "running" }
  | { readonly kind: "done"; readonly steps: readonly CheckStepItem[] }
  | { readonly kind: "failed"; readonly message: string };

/** Runs a connection test (ROUTE-5) and lets it be cancelled: the test's state, `start` with
 *  the command to run, and `cancel`. A test still running when the editor closes is
 *  cancelled. */
export function useCheck() {
  const { t } = useTranslation("shell");
  const [state, setState] = useState<CheckState>({ kind: "idle" });
  const running = useRef(false);
  const start = useCallback(
    async (
      run: () => Promise<{ status: "ok"; data: CheckStepItem[] | null } | { status: "error"; error: CommandError }>,
    ) => {
      running.current = true;
      setState({ kind: "running" });
      const result = await run();
      running.current = false;
      if (result.status === "error") setState({ kind: "failed", message: errorText(t, "test", result.error) });
      else if (result.data === null) setState({ kind: "idle" });
      else setState({ kind: "done", steps: result.data });
    },
    [t],
  );
  const cancel = useCallback(() => {
    if (running.current) void commands.cancelTest();
  }, []);
  useEffect(() => () => {
    if (running.current) void commands.cancelTest();
  }, []);
  return { state, start, cancel };
}

/** What a test found, each part of the route in order, written as text. */
export function CheckResults({ state, onCancel }: { state: CheckState; onCancel: () => void }) {
  const { t } = useTranslation("shell");
  switch (state.kind) {
    case "idle":
      return null;
    case "running":
      return (
        <div className="check-results" role="status">
          <p className="check-status">{t("check.running")}</p>
          <button type="button" className="button" onClick={onCancel}>
            {t("check.cancel")}
          </button>
        </div>
      );
    case "failed":
      return (
        <p className="dialog-error" role="alert">
          <Icon name="error" />
          <span>{state.message}</span>
        </p>
      );
    case "done": {
      const passed = state.steps.every((step) => step.outcome.kind === "reached");
      return (
        <div className="check-results" role="status">
          <p className="check-status">{passed ? t("check.passed") : t("check.notPassed")}</p>
          <ol className="check-steps">
            {state.steps.map((step, index) => {
              const text = checkStepText(step);
              const icon = step.outcome.kind === "reached" ? "reached" : step.outcome.kind === "failed" ? "failed" : "notTried";
              return (
                <li key={index} className={`check-step check-step-${step.outcome.kind}`}>
                  <Icon name={icon} />
                  <span className="check-part">{t(text.part.key, { ...text.part.values })}</span>
                  <span className="check-outcome">{sayText(t, text.outcome)}</span>
                </li>
              );
            })}
          </ol>
        </div>
      );
    }
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}
