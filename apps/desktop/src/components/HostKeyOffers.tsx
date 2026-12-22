import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { HostKeyOfferItem } from "../bindings";
import { commands } from "../bindings";
import { errorText } from "../errorText";
import { offerId, offersShown, offerText } from "../hostKeyOffers";
import { sayText } from "../sessionState";
import { Icon } from "./Icons";

/** The post-quantum host keys a session's servers proved (ADR-029), each until it is added or
 *  dismissed here. The core decides what may be done with each one, and adds it. */
export function HostKeyOffers({ session, offers }: { session: number; offers: readonly HostKeyOfferItem[] }) {
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(new Set());
  return offersShown(offers, dismissed).map((offer) => (
    <HostKeyOffer
      key={offerId(offer)}
      session={session}
      offer={offer}
      onDismiss={() => setDismissed((current) => new Set(current).add(offerId(offer)))}
    />
  ));
}

function HostKeyOffer({ session, offer, onDismiss }: { session: number; offer: HostKeyOfferItem; onDismiss: () => void }) {
  const { t } = useTranslation("shell");
  const [adding, setAdding] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const add = async () => {
    setAdding(true);
    // Once added, the core withdraws the offer, and this goes with it.
    const result = await commands.addHostKey(session, offer.hop);
    setAdding(false);
    setFailure(result.status === "ok" ? null : errorText(t, "addHostKey", result.error));
  };
  const copy = (line: string) =>
    void navigator.clipboard.writeText(line).then(
      () => setCopied(true),
      () => setCopied(false),
    );
  const place = offer.place;
  return (
    <div className="session-banner session-quick host-key-offer" role="status">
      <span>
        {sayText(t, offerText(offer))}
        {failure !== null && <span className="host-key-offer-failure">{failure}</span>}
      </span>
      {place.kind === "appFile" ? (
        <button type="button" className="button" disabled={adding} onClick={() => void add()}>
          {t("session.hostKeyAdd")}
        </button>
      ) : (
        <button type="button" className="button" onClick={() => copy(place.line)}>
          {copied ? t("session.hostKeyCopied") : t("session.hostKeyCopy")}
        </button>
      )}
      <button type="button" className="icon-button" aria-label={t("session.dismiss")} title={t("session.dismiss")} onClick={onDismiss}>
        <Icon name="close" />
      </button>
    </div>
  );
}
