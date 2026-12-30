import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, events, type WorkItem, type XServerStartItem } from "../bindings";
import { countedKey } from "../counted";
import { errorText } from "../errorText";
import { platformOf } from "../paste";
import { byKind, closable, type InstallStep, megabytes, notInstalled, type Offer, offered, percent, progressed, type UpdateState, xServerComesBack } from "../updates";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

const PLATFORM = platformOf(navigator.userAgent);

/** The line over the tabs when a newer version is available (SSH-76): it names the version and
 *  opens the update dialog; "Later" hides it until the app starts again. */
export function UpdateNotice({ offer, onUpdate, onLater }: { offer: Offer; onUpdate: () => void; onLater: () => void }) {
  const { t } = useTranslation("shell");
  return (
    <div className="update-notice" role="status">
      <span className="update-notice-text">{t("updates.notice", { version: offer.version })}</span>
      <button type="button" className="button" onClick={onUpdate}>
        {t("updates.update")}
      </button>
      <button type="button" className="button" onClick={onLater}>
        {t("updates.later")}
      </button>
    </div>
  );
}

/** Installing an update: what it cuts, asked first (nothing reconnects or starts again
 *  afterwards, but an X server that `xServerStart` starts with the app), and again, saying so, when something else is under way by then; then its download,
 *  which the core verifies against SpelaionSSH's signing key before anything closes or is
 *  installed. A refused update says so and changes nothing. */
export function UpdateDialog({ offer, xServerStart, onClose }: { offer: Offer; xServerStart: XServerStartItem | null; onClose: () => void }) {
  const { t, i18n } = useTranslation("shell");
  const [step, setStep] = useState<InstallStep>({ kind: "counting" });

  useEffect(() => {
    void commands.workUnderWay().then((result) => {
      setStep(result.status === "ok" ? { kind: "confirm", work: result.data, again: false } : { kind: "failed", text: errorText(t, "installUpdate", result.error) });
    });
  }, [t]);

  useEffect(() => {
    const listening = events.updateProgress.listen(({ payload }) => {
      setStep((current) => progressed(current, payload));
    });
    return () => {
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  const install = async (work: readonly WorkItem[]) => {
    setStep({ kind: "downloading", received: 0, total: null });
    const result = await commands.installUpdate(offer.version, [...work]);
    // On success the app ends and starts again as the new version: nothing comes back here.
    if (result.status === "ok") {
      setStep({ kind: "installing" });
      return;
    }
    setStep(notInstalled(result.error, errorText(t, "installUpdate", result.error)));
  };

  const cancel = () => {
    if (closable(step)) onClose();
  };

  /** What installing cuts: sessions alone in the words they have, anything else as a list. */
  const cut = (work: readonly WorkItem[]): string => {
    if (work.every((item) => item.kind === "session")) {
      return work.length === 1 ? t("updates.liveOne") : t("updates.liveMany", { count: String(work.length) });
    }
    const each = byKind(work).map(({ kind, count }) =>
      // Of the agents' work it is known only that there is some.
      kind === "agents" ? t("updates.work.agents") : t(countedKey(`updates.work.${kind}`, count), { count: String(count) }),
    );
    return t(xServerComesBack(work, xServerStart) ? "updates.underWayXServer" : "updates.underWay", { list: new Intl.ListFormat(i18n.language, { type: "conjunction" }).format(each) });
  };

  const body = () => {
    switch (step.kind) {
      case "counting":
        return <p className="dialog-note">{t("updates.counting")}</p>;
      case "confirm":
        return (
          <>
            {step.work.length > 0 ? (
              <p className="dialog-warning" role="alert">
                <Icon name="unencrypted" />
                <span>
                  {step.again && `${t("updates.startedMeanwhile")} `}
                  {cut(step.work)}
                </span>
              </p>
            ) : (
              <p className="dialog-note">{t("updates.nothingUnderWay")}</p>
            )}
            <p className="dialog-note">{t("updates.verifyNote")}</p>
            <div className="dialog-actions">
              <button type="button" className="button" data-autofocus onClick={onClose}>
                {t("updates.notNow")}
              </button>
              <button type="button" className="button button-primary" onClick={() => void install(step.work)}>
                {t("updates.install")}
              </button>
            </div>
          </>
        );
      case "downloading": {
        const done = percent(step.received, step.total);
        return (
          <>
            <progress className="update-progress" value={done ?? undefined} max={100} aria-label={t("updates.downloadingLabel")} />
            <p className="dialog-note" role="status">
              {step.total === null
                ? t("updates.downloadingUnknown", { received: megabytes(step.received) })
                : t("updates.downloading", { received: megabytes(step.received), total: megabytes(step.total) })}
            </p>
          </>
        );
      }
      case "installing":
        return (
          <p className="dialog-note" role="status">
            {PLATFORM === "linux" ? t("updates.installingLinux") : t("updates.installing")}
          </p>
        );
      case "refused":
      case "failed":
        return (
          <>
            <p className="dialog-error" role="alert">
              <Icon name="error" />
              <span>{step.text}</span>
            </p>
            <div className="dialog-actions">
              <button type="button" className="button" data-autofocus onClick={onClose}>
                {t("updates.close")}
              </button>
            </div>
          </>
        );
      default: {
        const unknown: never = step;
        return unknown;
      }
    }
  };

  return (
    <Dialog title={t("updates.title")} size="md" onCancel={cancel}>
      <p className="dialog-text">{t("updates.intro", { version: offer.version, current: offer.current })}</p>
      {(offer.notes ?? "").trim() !== "" && (
        <>
          <h3 className="update-notes-heading">{t("updates.notesHeading")}</h3>
          <div className="update-notes">{offer.notes}</div>
        </>
      )}
      {body()}
    </Dialog>
  );
}

/** The Updates category of Settings: the version this is, what the last check found, a check
 *  now, and the two settings, which the dialog saves like any other. */
export function UpdateStatus({ update, onCheck, onInstall }: { update: UpdateState; onCheck: () => void; onInstall: (offer: Offer) => void }) {
  const { t } = useTranslation("shell");
  const offer = offered(update);
  const line = (): string => {
    switch (update.kind) {
      case "unknown":
        return t("updates.notChecked");
      case "checking":
        return t("updates.checking");
      case "failed":
        return update.text;
      case "checked":
        switch (update.result.kind) {
          case "notConfigured":
            return t("updates.notConfigured", { current: update.result.current });
          case "upToDate":
            return t("updates.upToDate", { current: update.result.current });
          case "available":
            return t("updates.available", { version: update.result.version, current: update.result.current });
          default: {
            const unknown: never = update.result;
            return unknown;
          }
        }
      default: {
        const unknown: never = update;
        return unknown;
      }
    }
  };
  return (
    <div className="update-status">
      <p className={update.kind === "failed" ? "dialog-error" : "dialog-note"} role="status">
        {line()}
      </p>
      <div className="update-status-actions">
        <button type="button" className="button" disabled={update.kind === "checking"} onClick={onCheck}>
          {t("updates.checkNow")}
        </button>
        {offer !== null && (
          <button type="button" className="button button-primary" onClick={() => onInstall(offer)}>
            {t("updates.update")}
          </button>
        )}
      </div>
    </div>
  );
}
