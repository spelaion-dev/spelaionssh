// What a session says of its key exchanges (AUTH-10): the padlock beside its status, and the
// words for it and for a tab's tooltip. Whether an exchange is post-quantum, and which
// algorithms are legacy, are the core's to say; nothing here decides it. The green padlock is
// about the key exchange only: host keys and the person's keys are classical, so no text here
// may call a connection safe against quantum computers.
import type { TFunction } from "i18next";
import type { KeyExchangeItem } from "./bindings";

/** What the padlock says, worst first:
 *  - `legacy`: the session uses an algorithm only the `legacy_algorithms` switch offers
 *    (ADR-019), which is no longer considered safe. An open, red padlock.
 *  - `classical`: no legacy algorithm, but a hop's key exchange is not post-quantum, so a
 *    recording taken there can be read later. A closed, amber padlock.
 *  - `postQuantum`: every hop's key exchange is post-quantum. A closed, green padlock.
 *  `null` for a session with no key exchange (not connected yet, Telnet, a local shell): it
 *  shows no padlock. */
export type ExchangeTone = "legacy" | "classical" | "postQuantum";

export function exchangeTone(exchanges: readonly KeyExchangeItem[], legacy: readonly string[]): ExchangeTone | null {
  if (legacy.length > 0) return "legacy";
  if (exchanges.length === 0) return null;
  return exchanges.every((exchange) => exchange.postQuantum) ? "postQuantum" : "classical";
}

/** Every hop's exchange and whether it is post-quantum; a route of several hops says which hop
 *  each is. `null` when the session has none. */
export function exchangesLine(t: TFunction<"shell">, exchanges: readonly KeyExchangeItem[]): string | null {
  if (exchanges.length === 0) return null;
  return exchanges
    .map((exchange) => {
      const said = exchange.postQuantum
        ? t("shell:session.exchangePostQuantum", { name: exchange.name })
        : t("shell:session.exchangeClassical", { name: exchange.name });
      return exchanges.length > 1 ? t("shell:session.exchangeAtHop", { hop: exchange.hop, exchange: said }) : said;
    })
    .join("; ");
}

/** The padlock's short label and what it says when pointed at; `null` with nothing to say. */
export function exchangeIndicator(
  t: TFunction<"shell">,
  exchanges: readonly KeyExchangeItem[],
  legacy: readonly string[],
): { readonly tone: ExchangeTone; readonly label: string; readonly detail: string } | null {
  const tone = exchangeTone(exchanges, legacy);
  if (tone === null) return null;
  const line = exchangesLine(t, exchanges) ?? "";
  switch (tone) {
    case "legacy":
      return {
        tone,
        label: t("shell:session.keyExchangeLegacy"),
        detail: t("shell:session.keyExchangeLegacyDetail", { algorithms: legacy.join(", "), exchanges: line }),
      };
    case "classical":
      return {
        tone,
        label: t("shell:session.keyExchangeClassical"),
        detail: t("shell:session.keyExchangeClassicalDetail", { exchanges: line }),
      };
    case "postQuantum":
      return {
        tone,
        label: t("shell:session.keyExchangePostQuantum"),
        detail: t("shell:session.keyExchangePostQuantumDetail", { exchanges: line }),
      };
    default: {
      const unknown: never = tone;
      return unknown;
    }
  }
}
