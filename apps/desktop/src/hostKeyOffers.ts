// What a session says of the post-quantum host keys its servers proved (ADR-029, SSH-219). No
// window needed, so it is tested in scripts/.
import type { HostKeyOfferItem } from "./bindings";
import type { StateText } from "./sessionState";

/** What tells an offer from the session's others: its hop, and the key it proved there. */
export function offerId(offer: HostKeyOfferItem): string {
  return `${offer.hop} ${offer.fingerprint}`;
}

/** The offers still to show: those the person has not dismissed. */
export function offersShown(offers: readonly HostKeyOfferItem[], dismissed: ReadonlySet<string>): readonly HostKeyOfferItem[] {
  return offers.filter((offer) => !dismissed.has(offerId(offer)));
}

/** What an offer says before anything is written: whose key it is, what adding it changes, and
 *  that a SpelaionDB older than 0.21.0 will refuse the host. */
export function offerText(offer: HostKeyOfferItem): StateText {
  const values = { host: offer.host, fingerprint: offer.fingerprint };
  const place = offer.place;
  switch (place.kind) {
    case "appFile":
      return { key: "session.hostKeyOffer", values };
    case "teamFile":
      return { key: "session.hostKeyOfferTeam", values: { ...values, file: place.file } };
    default: {
      const unknown: never = place;
      return unknown;
    }
  }
}
