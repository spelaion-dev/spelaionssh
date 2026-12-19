import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ApprovalAnswerItem, ApprovalCallItem, ApprovalRequestItem_Serialize } from "../bindings";
import { commands, events } from "../bindings";
import { folderName } from "../agents";
import { sizeText } from "../explorer";

/** Agents' calls waiting for the person's approval (ADR-034, SSH-217), on the servers where they
 *  turned it on: one card each, at most one per server, with exactly what would run or be sent.
 *  The cards take no focus and have no default button: Enter typed into a terminal never answers
 *  one. Whether a call runs is the core's to decide; this only shows it and passes the answer. */
export function Approvals() {
  const { t, i18n } = useTranslation("shell");
  const [waiting, setWaiting] = useState<readonly ApprovalRequestItem_Serialize[]>([]);

  useEffect(() => {
    let live = true;
    const read = () =>
      void commands.waitingApprovals().then((list) => {
        if (live) setWaiting(list);
      });
    read();
    const listening = events.approvalsChanged.listen(read);
    return () => {
      live = false;
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  if (waiting.length === 0) return null;

  const answer = (id: string, given: ApprovalAnswerItem) => {
    // The list is read again when the core says the question ended, answered or not.
    setWaiting((current) => current.filter((request) => request.id !== id));
    void commands.answerApproval(id, given);
  };
  const serverOf = (request: ApprovalRequestItem_Serialize) =>
    request.connection.folder == null
      ? request.serverName
      : t("agents.teamServer", { id: request.serverName, folder: folderName(request.connection.folder) });
  const titleOf = (call: ApprovalCallItem, server: string): string => {
    switch (call.kind) {
      case "runCommand":
        return t("approvals.runCommandTitle", { server });
      case "writeFile":
        return t("approvals.writeFileTitle", { server });
      case "sendInput":
        return t("approvals.sendInputTitle", { server });
      default: {
        const unknown: never = call;
        return unknown;
      }
    }
  };
  const body = (call: ApprovalCallItem) => {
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
  };

  return (
    <div className="approvals" aria-live="polite">
      {waiting.map((request) => {
        const title = titleOf(request.call, serverOf(request));
        return (
          <section key={request.id} className="approval-card" aria-label={title} data-approval={request.id}>
            <h2 className="approval-title">{title}</h2>
            <p className="approval-line approval-client">{t("approvals.client", { client: request.client })}</p>
            {body(request.call)}
            <p className="approval-line approval-client">{t("approvals.note")}</p>
            <div className="approval-actions">
              <button type="button" className="button" onClick={() => answer(request.id, "refuse")}>
                {t("approvals.refuse")}
              </button>
              <button type="button" className="button" onClick={() => answer(request.id, "approve")}>
                {t("approvals.approve")}
              </button>
            </div>
          </section>
        );
      })}
    </div>
  );
}
