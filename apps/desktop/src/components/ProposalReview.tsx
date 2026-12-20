import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type {
  ProposalAcceptedItem_Serialize as ProposalAccepted,
  ProposalReviewItem_Serialize as ProposalReview,
  ReviewEnvironmentItem,
} from "../bindings";
import { commands } from "../bindings";
import { errorDetail } from "../connections";
import { badgeClass, environmentName } from "../environment";
import { errorText } from "../errorText";
import {
  acceptedTexts,
  byFolder,
  flagSummary,
  flagText,
  nextOrder,
  personalFolders,
  reachesText,
  tickedByDefault,
  type TypeOrder,
  unreadableText,
} from "../proposals";
import { sayText } from "../sessionState";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** How long the destination waits after the last key before the core reviews it again. */
const DESTINATION_WAIT_MS = 300;

/** Where the review stands. */
type Step =
  | { readonly kind: "loading" }
  | { readonly kind: "review"; readonly review: ProposalReview }
  | { readonly kind: "answering"; readonly review: ProposalReview }
  | { readonly kind: "added"; readonly accepted: ProposalAccepted; readonly destination: string }
  | { readonly kind: "failed"; readonly message: string };

/** The review of an agent's proposal of connections (ADR-035 §6, SSH-276), built like the
 *  importers' preview: the connections by folder, each with a box (ticked by default unless the
 *  core flagged it), what each would reach and its environment type (sortable), the flags on
 *  each and summed at the top; the destination, `from-agents-<date>` by default, which the
 *  person can rename or pick among their personal folders, the core reviewing it again; then
 *  Add the ticked or Refuse. Everything shown is the core's review: nothing is checked here. */
export function ProposalReviewDialog({ id, onClose }: { id: number; onClose: () => void }) {
  const { t, i18n } = useTranslation("shell");
  const dialogId = useId();
  const [step, setStep] = useState<Step>({ kind: "loading" });
  const [destination, setDestination] = useState<string | null>(null);
  const [destinationProblem, setDestinationProblem] = useState<string | null>(null);
  const [ticked, setTicked] = useState<ReadonlySet<number>>(new Set());
  const [order, setOrder] = useState<TypeOrder>("call");
  const [failure, setFailure] = useState<string | null>(null);
  const [folders, setFolders] = useState<readonly string[]>([]);
  // Only the latest question's answer is shown: an older one, answered late, is dropped.
  const asked = useRef(0);

  useEffect(() => {
    void commands.listConnections().then((result) => {
      if (result.status === "ok") setFolders(personalFolders(result.data.folders, i18n.language));
    });
  }, [i18n.language]);

  // The review for the destination typed, a moment after the last key; the first one for the
  // proposal's own default.
  useEffect(() => {
    const question = ++asked.current;
    const timer = window.setTimeout(
      () => {
        void commands.proposalReview(id, destination).then((result) => {
          if (question !== asked.current) return;
          if (result.status === "ok") {
            setStep({ kind: "review", review: result.data });
            setTicked(tickedByDefault(result.data.connections));
            setDestinationProblem(null);
          } else if (destination !== null && result.error.kind === "unreadable" && result.error.reason.kind === "proposalDestination") {
            setDestinationProblem(sayText(t, errorDetail(result.error)));
          } else {
            setStep({ kind: "failed", message: errorText(t, "readProposal", result.error) });
          }
        });
      },
      destination === null ? 0 : DESTINATION_WAIT_MS,
    );
    return () => window.clearTimeout(timer);
  }, [id, destination, t]);

  const typeName = (environment: ReviewEnvironmentItem): string => {
    switch (environment.kind) {
      case "type":
        return environmentName(t, environment.name);
      case "none":
        return "";
      case "unknown":
        return environment.id;
      case "cannotBeTold":
        return t("proposals.typeCannotBeTold");
      default: {
        const unknown: never = environment;
        return unknown;
      }
    }
  };
  const typeBadge = (environment: ReviewEnvironmentItem) => {
    switch (environment.kind) {
      case "type":
        return <span className={badgeClass(environment)}>{environmentName(t, environment.name)}</span>;
      case "none":
        return <span className="proposal-muted">{t("proposals.noType")}</span>;
      case "unknown":
        return <span className="badge tone-neutral">{environment.id}</span>;
      case "cannotBeTold":
        return <span className="badge tone-neutral">{t("proposals.typeCannotBeTold")}</span>;
      default: {
        const unknown: never = environment;
        return unknown;
      }
    }
  };

  const add = async (review: ProposalReview) => {
    setFailure(null);
    setStep({ kind: "answering", review });
    const result = await commands.acceptProposal(id, review.destination, [...ticked]);
    if (result.status === "ok") setStep({ kind: "added", accepted: result.data, destination: review.destination });
    else {
      setFailure(errorText(t, "acceptProposal", result.error));
      setStep({ kind: "review", review });
    }
  };
  const refuse = async (review: ProposalReview) => {
    setFailure(null);
    setStep({ kind: "answering", review });
    const result = await commands.refuseProposal(id);
    if (result.status === "ok") onClose();
    else {
      setFailure(errorText(t, "refuseProposal", result.error));
      setStep({ kind: "review", review });
    }
  };

  const review = step.kind === "review" || step.kind === "answering" ? step.review : null;
  const answering = step.kind === "answering";
  const exact = new Intl.DateTimeFormat(i18n.language, { dateStyle: "medium", timeStyle: "short" });
  const description =
    review === null
      ? undefined
      : t("proposals.reviewDescription", {
          client: review.proposal.client,
          count: String(review.proposal.connections),
          when: exact.format(new Date(review.proposal.receivedAtMs ?? 0)),
        });
  const summary = review === null ? [] : flagSummary(review.connections);
  const unreadable = review === null ? null : unreadableText(review.unreadable);
  const sortLabel = t("proposals.sortByType");

  return (
    <Dialog title={t("proposals.reviewTitle")} {...(description === undefined ? {} : { description })} size="lg" onCancel={onClose}>
      {step.kind === "loading" && <p className="dialog-text">{t("proposals.reading")}</p>}
      {step.kind === "failed" && (
        <p className="dialog-error" role="alert">
          <Icon name="error" />
          <span>{step.message}</span>
        </p>
      )}
      {review !== null && (
        <div className="proposal-review">
          <div className="field">
            <label htmlFor={`${dialogId}-destination`}>{t("proposals.destination")}</label>
            <input
              id={`${dialogId}-destination`}
              className="input input-code"
              list={`${dialogId}-folders`}
              spellCheck={false}
              value={destination ?? review.destination}
              aria-invalid={destinationProblem !== null}
              aria-describedby={`${dialogId}-destination-help`}
              disabled={answering}
              onChange={(event) => setDestination(event.target.value)}
            />
            <datalist id={`${dialogId}-folders`}>
              {folders.map((folder) => (
                <option key={folder} value={folder} />
              ))}
            </datalist>
            {destinationProblem !== null ? (
              <p id={`${dialogId}-destination-help`} className="field-error">
                <Icon name="error" />
                {t("proposals.destinationProblem", { detail: destinationProblem })}
              </p>
            ) : (
              <p id={`${dialogId}-destination-help`} className="field-help">
                {t("proposals.destinationHelp")}
              </p>
            )}
          </div>
          {summary.length > 0 && (
            <ul className="proposal-summary" aria-label={t("proposals.summaryLabel")}>
              {summary.map((line, index) => (
                <li key={`${line.key}-${index}`}>
                  <Icon name="flagged" />
                  <span>{sayText(t, line)}</span>
                </li>
              ))}
            </ul>
          )}
          {unreadable !== null && <p className="dialog-note">{sayText(t, unreadable)}</p>}
          <table className="review-table proposal-table">
            <thead>
              <tr>
                <th scope="col" className="proposal-tick" aria-label={t("proposals.add")} />
                <th scope="col">{t("proposals.connection")}</th>
                <th scope="col">{t("proposals.reachesHeading")}</th>
                <th scope="col" aria-sort={order === "call" ? undefined : order}>
                  <button type="button" className="proposal-sort" title={sortLabel} onClick={() => setOrder(nextOrder(order))}>
                    {t("proposals.type")}
                    {order !== "call" && <Icon name={order === "ascending" ? "moveUp" : "moveDown"} />}
                  </button>
                </th>
              </tr>
            </thead>
            {byFolder(review.connections, order, typeName, i18n.language).map((group) => (
              <tbody key={group.folder}>
                <tr className="proposal-folder">
                  <th scope="colgroup" colSpan={4}>
                    <Icon name="folder" />
                    <span className="input-code">{group.folder}</span>
                  </th>
                </tr>
                {group.connections.map((connection) => {
                  const box = `${dialogId}-item-${connection.item}`;
                  return (
                    <tr key={connection.item} className="proposal-row" data-flagged={connection.flags.length > 0 || undefined}>
                      <td className="proposal-tick">
                        <input
                          id={box}
                          type="checkbox"
                          className="checkbox"
                          checked={ticked.has(connection.item)}
                          disabled={answering}
                          aria-label={t("proposals.tick", { name: connection.name })}
                          onChange={(event) => {
                            const on = event.target.checked;
                            setTicked((current) => {
                              const next = new Set(current);
                              if (on) next.add(connection.item);
                              else next.delete(connection.item);
                              return next;
                            });
                          }}
                        />
                      </td>
                      <td>
                        <label htmlFor={box} className="proposal-name">
                          {connection.name}
                        </label>
                        <span className="proposal-muted input-code">{connection.id}</span>
                        {connection.flags.length > 0 && (
                          <ul className="proposal-flags">
                            {connection.flags.map((flag, index) => (
                              <li key={`${flag.kind}-${index}`}>{sayText(t, flagText(flag))}</li>
                            ))}
                          </ul>
                        )}
                      </td>
                      <td className="input-code">
                        <span>{sayText(t, reachesText(connection.reaches, errorDetail))}</span>
                        {connection.profile !== null && (
                          <span className="proposal-muted">{t("proposals.profile", { name: connection.profile })}</span>
                        )}
                      </td>
                      <td>{typeBadge(connection.environment)}</td>
                    </tr>
                  );
                })}
              </tbody>
            ))}
          </table>
          <p className="dialog-note">{t("proposals.accessOff")}</p>
        </div>
      )}
      {step.kind === "added" && (
        <ul className="proposal-added" role="status">
          {acceptedTexts(step.accepted, step.destination, errorDetail).map((line, index) => (
            <li key={`${line.key}-${index}`}>{sayText(t, line)}</li>
          ))}
        </ul>
      )}
      {failure !== null && (
        <p className="dialog-error" role="alert">
          <Icon name="error" />
          <span>{failure}</span>
        </p>
      )}
      <div className="dialog-actions">
        {review !== null && (
          <button type="button" className="button dialog-actions-start" disabled={answering} onClick={() => void refuse(review)}>
            {t("proposals.refuse")}
          </button>
        )}
        <button type="button" className="button" onClick={onClose}>
          {step.kind === "added" ? t("proposals.close") : t("dialog.cancel")}
        </button>
        {review !== null && (
          <button
            type="button"
            className="button button-primary"
            disabled={answering || ticked.size === 0 || destinationProblem !== null || (destination !== null && destination !== review.destination)}
            onClick={() => void add(review)}
          >
            {t("proposals.addTicked", { count: String(ticked.size) })}
          </button>
        )}
      </div>
    </Dialog>
  );
}
