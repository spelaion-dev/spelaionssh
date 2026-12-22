import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import type { ApprovalAnswerItem, ApprovalCallItem, ApprovalRequestItem_Serialize, ApprovalTargetItem } from "../bindings";
import { commands } from "../bindings";
import { clock, folderName } from "../agents";
import { followApprovals } from "../approvals";
import { errorText } from "../errorText";
import { sizeText } from "../explorer";

/** Agents' calls waiting for the person's approval (ADR-034, ADR-039, SSH-217, SSH-318): one card
 *  each, at most one per server or cluster entry, with exactly what would run or be sent, where,
 *  and the time left. The cards take no focus and have no default button: Enter typed into a
 *  terminal never answers one. Whether a call runs is the core's to decide; this only shows it
 *  and passes the answer. */
export function Approvals() {
  const { t } = useTranslation("shell");
  const { waiting, answer, refuseAndMakeReadOnly, failure, forgetFailure } = useWaitingApprovals();

  if (waiting.length === 0 && failure === null) return null;

  return (
    <div className="approvals" aria-live="polite">
      {failure !== null && (
        <section className="approval-card approval-failure" role="alert" aria-label={t("approvals.notReadOnly")}>
          <h2 className="approval-title">{t("approvals.notReadOnly")}</h2>
          <p className="approval-line">{failure}</p>
          <div className="approval-actions">
            <button type="button" className="button" onClick={forgetFailure}>
              {t("dialog.close")}
            </button>
          </div>
        </section>
      )}
      {waiting.map((request) => {
        const title = approvalTitle(t, request);
        return (
          <section key={request.id} className="approval-card" aria-label={title} data-approval={request.id}>
            <h2 className="approval-title">{title}</h2>
            <p className="approval-line approval-client">{t("approvals.client", { client: request.client })}</p>
            <ApprovalBody call={request.call} />
            <ApprovalTimeLeft className="approval-line approval-client" until={request.until} />
            <div className="approval-actions">
              <ApprovalButtons
                onAnswer={(given) => answer(request.id, given)}
                onRefuseAndMakeReadOnly={() => refuseAndMakeReadOnly(request.id)}
              />
            </div>
          </section>
        );
      })}
    </div>
  );
}

/** The answers to a waiting call: refuse, approve, or refuse and make every agent read-only
 *  (ADR-039). None is the default. */
export function ApprovalButtons({
  onAnswer,
  onRefuseAndMakeReadOnly,
}: {
  onAnswer: (given: ApprovalAnswerItem) => void;
  onRefuseAndMakeReadOnly: () => void;
}) {
  const { t } = useTranslation("shell");
  return (
    <>
      <button type="button" className="button" onClick={() => onAnswer("refuse")}>
        {t("approvals.refuse")}
      </button>
      <button type="button" className="button" onClick={() => onAnswer("approve")}>
        {t("approvals.approve")}
      </button>
      <button type="button" className="button" onClick={onRefuseAndMakeReadOnly}>
        {t("approvals.refuseAndReadOnly")}
      </button>
    </>
  );
}

/** What happens with no answer, and the time left, counted down. A `timer` is not read aloud at
 *  each second. */
export function ApprovalTimeLeft({ until, className }: { until: number; className: string }) {
  const { t } = useTranslation("shell");
  const [now, setNow] = useState(() => performance.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(performance.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  return (
    <p className={className} role="timer">
      {t("approvals.note", { time: clock(until - now) })}
    </p>
  );
}

/** A waiting call, with when its time ends on this page's own clock (`performance.now()`). */
export type WaitingApproval = ApprovalRequestItem_Serialize & { readonly until: number };

/** The calls waiting for the person's answer, as the core lists them, and how to answer one:
 *  read again whenever the core says one was asked, answered, withdrawn or ended. One answered
 *  is hidden at once, until the core's list comes. `failure` says why every agent was not made
 *  read-only by the call's third button; the call was refused all the same. */
export function useWaitingApprovals(): {
  readonly waiting: readonly WaitingApproval[];
  readonly answer: (id: string, given: ApprovalAnswerItem) => void;
  readonly refuseAndMakeReadOnly: (id: string) => void;
  readonly failure: string | null;
  readonly forgetFailure: () => void;
} {
  const { t } = useTranslation("shell");
  const [waiting, setWaiting] = useState<readonly WaitingApproval[]>([]);
  const [failure, setFailure] = useState<string | null>(null);
  useEffect(
    () =>
      followApprovals((list) => {
        const now = performance.now();
        setWaiting(list.map((request) => ({ ...request, until: now + request.leftMs })));
      }),
    [],
  );
  const hide = (id: string) => setWaiting((current) => current.filter((request) => request.id !== id));
  return {
    waiting,
    answer: (id, given) => {
      hide(id);
      void commands.answerApproval(id, given);
    },
    refuseAndMakeReadOnly: (id) => {
      hide(id);
      void commands
        .refuseAndMakeAgentsReadOnly(id)
        .then((result) => setFailure(result.status === "ok" ? null : errorText(t, "makeReadOnly", result.error)));
    },
    failure,
    forgetFailure: () => setFailure(null),
  };
}

type Translate = TFunction<"shell">;

/** Where a waiting call would run, as the cards and the MCP agents page name it: the server, or
 *  the container or the pod as the agent named it, with its server or cluster entry. */
export function approvalPlace(t: Translate, target: ApprovalTargetItem): string {
  const of = (name: string, folder: string | null | undefined) =>
    folder == null ? name : t("agents.teamServer", { id: name, folder: folderName(folder) });
  switch (target.kind) {
    case "server":
      return of(target.name, target.connection.folder);
    case "container": {
      const server = of(target.name, target.connection.folder);
      return target.engine === null
        ? t("approvals.container", { container: target.container, server })
        : t("approvals.containerOf", { container: target.container, engine: target.engine, server });
    }
    case "pod": {
      const cluster = of(t("agents.clusterNamed", { id: target.name }), target.folder);
      return target.container === null
        ? t("approvals.pod", { pod: target.pod, cluster })
        : t("approvals.podContainer", { container: target.container, pod: target.pod, cluster });
    }
    default: {
      const unknown: never = target;
      return unknown;
    }
  }
}

/** The question a waiting call asks. */
export function approvalTitle(t: Translate, { call, target }: Pick<ApprovalRequestItem_Serialize, "call" | "target">): string {
  const place = approvalPlace(t, target);
  switch (call.kind) {
    case "runCommand":
      return target.kind === "server" ? t("approvals.runCommandTitle", { server: place }) : t("approvals.runCommandInTitle", { place });
    case "writeFile":
      return target.kind === "server" ? t("approvals.writeFileTitle", { server: place }) : t("approvals.writeFileInTitle", { place });
    case "sendInput":
      return t("approvals.sendInputTitle", { server: place });
    default: {
      const unknown: never = call;
      return unknown;
    }
  }
}

/** Exactly what a waiting call would run or send. */
export function ApprovalBody({ call }: { call: ApprovalCallItem }) {
  const { t, i18n } = useTranslation("shell");
  switch (call.kind) {
    case "runCommand":
      return <pre className="approval-code">{call.command}</pre>;
    case "writeFile":
      return (
        <>
          <pre className="approval-code">{call.path}</pre>
          <p className="approval-line">{t("approvals.writeFileSize", { size: sizeText(call.bytes, i18n.language) })}</p>
        </>
      );
    case "sendInput":
      return (
        <>
          {call.text !== "" && <pre className="approval-code">{call.text}</pre>}
          {call.keys.length > 0 && <p className="approval-line">{t("approvals.sendInputKeys", { keys: call.keys.join(", ") })}</p>}
          <p className="approval-label">{t("approvals.screen")}</p>
          <pre className="approval-screen">{call.screen.join("\n")}</pre>
        </>
      );
    default: {
      const unknown: never = call;
      return unknown;
    }
  }
}
