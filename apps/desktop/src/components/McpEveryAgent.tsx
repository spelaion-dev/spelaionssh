import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AgentRuleItem, AgentServersItem } from "../bindings";
import { type About, accessOf, type Capability, changingOf, isGuarded, loosened } from "../agents";
import { Dialog } from "./Dialog";
import { PagePanel } from "./FullPage";
import { TypedNumber } from "./SettingsDialog";

/** Read-only, or asking before every write, being turned off: where agents could then change
 *  something again, or do it unasked, and the question the person is at. The second one is only
 *  for the guarded places, and is asked when there are any (MCP-8). */
type Confirming = {
  readonly turnsOff: "readOnly" | "approveEveryWrite";
  readonly places: readonly About[];
  readonly guarded: readonly About[];
  readonly step: "first" | "second";
};

/** What holds for every agent (ADR-039, SSH-318), at the top of the MCP agents page's Security:
 *  read-only, asking the person before every write, how long a call waits for the answer, and
 *  the notification that says one waits. Turning one on asks nothing. Turning read-only off is
 *  asked once, saying what comes back, and again when a guarded server or cluster is among it;
 *  turning the asking off is asked twice when a guarded one would stop being asked about. The
 *  core refuses it otherwise. */
export function McpEveryAgent({
  listing,
  save,
  nameOf,
  capabilityName,
  environmentNameOf,
}: {
  listing: AgentServersItem;
  /** Sets a rule through the core and reads the page's listing again. */
  save: (rule: AgentRuleItem, confirmedTwice: boolean) => Promise<void>;
  /** How the page names a server, its containers or a cluster entry's pods. */
  nameOf: (about: About) => string;
  capabilityName: (capability: Capability) => string;
  environmentNameOf: (about: About) => string;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [confirming, setConfirming] = useState<Confirming | null>(null);
  const { rules } = listing;
  const broken = listing.problem !== null;

  const setReadOnly = (on: boolean) => {
    if (on) return void save({ kind: "readOnly", on }, false);
    const places = loosened(listing, { kind: "readOnly", on });
    setConfirming({ turnsOff: "readOnly", places, guarded: places.filter(isGuarded), step: "first" });
  };
  const setApproveEveryWrite = (on: boolean) => {
    const places = loosened(listing, { kind: "approveEveryWrite", on });
    const guarded = places.filter(isGuarded);
    if (guarded.length === 0) return void save({ kind: "approveEveryWrite", on }, false);
    setConfirming({ turnsOff: "approveEveryWrite", places, guarded, step: "first" });
  };
  const turnOff = ({ turnsOff, guarded }: Confirming) => {
    setConfirming(null);
    void save({ kind: turnsOff, on: false }, guarded.length > 0);
  };

  return (
    <>
      <PagePanel title={t("mcpPage.security.everyTitle")} titleId={`${id}-every`}>
        <div className="page-panel-body agents-every">
          <label className="check-field agents-read-only">
            <input
              type="checkbox"
              className="checkbox"
              checked={rules.readOnly}
              disabled={broken}
              onChange={(event) => setReadOnly(event.target.checked)}
            />
            <span className="check-text">
              <span className="mcp-switch-label">{t("mcpPage.security.readOnly")}</span>
              <span className="muted">{t("mcpPage.security.readOnlyHelp")}</span>
            </span>
          </label>
          <label className="check-field agents-every-write">
            <input
              type="checkbox"
              className="checkbox"
              checked={rules.approveEveryWrite}
              disabled={broken}
              onChange={(event) => setApproveEveryWrite(event.target.checked)}
            />
            <span className="mcp-switch-label">{t("mcpPage.security.approveEveryWrite")}</span>
          </label>
          <TypedNumber
            id={`${id}-wait`}
            label={t("mcpPage.security.wait")}
            help={t("mcpPage.security.waitHelp")}
            value={rules.approvalWaitSeconds}
            range={broken ? null : { min: rules.shortestWaitSeconds, max: rules.longestWaitSeconds }}
            error={null}
            onCommit={(seconds) => void save({ kind: "approvalWaitSeconds", seconds }, false)}
          />
          <label className="check-field agents-notice">
            <input
              type="checkbox"
              className="checkbox"
              checked={rules.approvalNotice}
              disabled={broken}
              onChange={(event) => void save({ kind: "approvalNotice", on: event.target.checked }, false)}
            />
            <span className="mcp-switch-label">{t("mcpPage.security.notice")}</span>
          </label>
        </div>
      </PagePanel>

      {confirming !== null && (
        <Dialog
          title={
            confirming.step === "second"
              ? t("agents.confirmAgainTitle")
              : confirming.turnsOff === "readOnly"
                ? t("mcpPage.security.readOnlyOffTitle")
                : t("mcpPage.security.everyWriteOffTitle")
          }
          size="md"
          onCancel={() => setConfirming(null)}
        >
          {confirming.step === "second" ? (
            <>
              <p className="dialog-text">{t("mcpPage.security.againBody")}</p>
              <ul className="open-many-list">
                {confirming.guarded.map((about) => (
                  <li key={nameOf(about)}>
                    {t("mcpPage.security.placeOfType", { place: nameOf(about), environment: environmentNameOf(about) })}
                  </li>
                ))}
              </ul>
            </>
          ) : (
            <>
              <p className="dialog-text">
                {confirming.turnsOff === "approveEveryWrite"
                  ? t("mcpPage.security.everyWriteOffBody")
                  : confirming.places.length === 0
                    ? t("mcpPage.security.readOnlyOffNothing")
                    : t("mcpPage.security.readOnlyOffBody")}
              </p>
              {confirming.places.length > 0 && (
                <ul className="open-many-list">
                  {confirming.places.map((about) => (
                    <li key={nameOf(about)}>
                      {t("mcpPage.security.placeAllows", {
                        place: nameOf(about),
                        capabilities: changingOf(accessOf(about)).map(capabilityName).join(", "),
                      })}
                    </li>
                  ))}
                </ul>
              )}
            </>
          )}
          {confirming.turnsOff === "approveEveryWrite" && rules.readOnly && <p className="dialog-text">{t("agents.confirmReadOnly")}</p>}
          {confirming.turnsOff === "approveEveryWrite" && <p className="dialog-text">{t("agents.confirmEndsApproval")}</p>}
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setConfirming(null)}>
              {t("dialog.cancel")}
            </button>
            {confirming.step === "first" && confirming.guarded.length > 0 ? (
              <button type="button" className="button button-primary" onClick={() => setConfirming({ ...confirming, step: "second" })}>
                {t("agents.confirmContinue")}
              </button>
            ) : (
              <button type="button" className="button button-danger" onClick={() => turnOff(confirming)}>
                {confirming.turnsOff === "readOnly" ? t("mcpPage.security.readOnlyOff") : t("mcpPage.security.everyWriteOff")}
              </button>
            )}
          </div>
        </Dialog>
      )}
    </>
  );
}
