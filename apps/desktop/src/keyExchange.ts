// What a session says of its key exchanges, host keys and logins (AUTH-10, ADR-029): the
// padlock beside its status, and the words for it and for a tab's tooltip. Whether each part is
// post-quantum, whether the whole session is, and which algorithms are legacy, are the core's to
// say; nothing here decides it. The padlock's colour is the key exchanges' alone. No text here
// may call a connection safe against quantum computers.
import type { TFunction } from "i18next";
import type { HostKeyItem, KeyExchangeItem, LoginItem } from "./bindings";

/** What a session agreed, as the core announced it: each hop's parts, and whether every part
 *  of every hop is post-quantum. */
export type Agreed = { readonly hops: readonly KeyExchangeItem[]; readonly throughout: boolean };

/** A session with nothing agreed yet. */
export const NOTHING_AGREED: Agreed = { hops: [], throughout: false };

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

/** One hop's exchange and whether it is post-quantum. */
function exchangeText(t: TFunction<"shell">, exchange: KeyExchangeItem): string {
  return exchange.postQuantum
    ? t("shell:session.exchangePostQuantum", { name: exchange.name })
    : t("shell:session.exchangeClassical", { name: exchange.name });
}

/** Every hop's exchange and whether it is post-quantum; a route of several hops says which hop
 *  each is. `null` when the session has none. */
export function exchangesLine(t: TFunction<"shell">, exchanges: readonly KeyExchangeItem[]): string | null {
  if (exchanges.length === 0) return null;
  return exchanges
    .map((exchange) => {
      const said = exchangeText(t, exchange);
      return exchanges.length > 1 ? t("shell:session.exchangeAtHop", { hop: exchange.hop, exchange: said }) : said;
    })
    .join("; ");
}

/** The host key a hop's server proved itself with, as the core said it. */
export function hostKeyText(t: TFunction<"shell">, hostKey: HostKeyItem): string {
  switch (hostKey.kind) {
    case "key":
      return hostKey.postQuantum
        ? t("shell:session.hostKeyPostQuantum", { algorithm: hostKey.algorithm })
        : t("shell:session.hostKeyClassical", { algorithm: hostKey.algorithm });
    case "certificate": {
      const values = { algorithm: hostKey.algorithm, authority: hostKey.authority };
      return hostKey.postQuantum
        ? t("shell:session.hostCertificatePostQuantum", values)
        : t("shell:session.hostCertificateClassical", values);
    }
    case "classicalAuthorityTrusted":
      return t("shell:session.hostKeyUnderClassicalAuthority", { algorithm: hostKey.algorithm });
    default: {
      const unknown: never = hostKey;
      return unknown;
    }
  }
}

/** How the person logged in at a hop, as the core said it. */
export function loginText(t: TFunction<"shell">, login: LoginItem): string {
  switch (login.kind) {
    case "key":
      return login.postQuantum
        ? t("shell:session.loginKeyPostQuantum", { algorithm: login.algorithm })
        : t("shell:session.loginKeyClassical", { algorithm: login.algorithm });
    case "certificate": {
      const values = { algorithm: login.algorithm, authority: login.authority };
      return login.postQuantum
        ? t("shell:session.loginCertificatePostQuantum", values)
        : t("shell:session.loginCertificateClassical", values);
    }
    case "password":
      return t("shell:session.loginPassword");
    case "keyboardInteractive":
      return t("shell:session.loginKeyboardInteractive");
    default: {
      const unknown: never = login;
      return unknown;
    }
  }
}

/** Each hop's three parts, a line each; a route of several hops says which hop each is. */
export function hopLines(t: TFunction<"shell">, hops: readonly KeyExchangeItem[]): string[] {
  return hops.map((hop) => {
    const values = { exchange: exchangeText(t, hop), hostKey: hostKeyText(t, hop.hostKey), login: loginText(t, hop.login) };
    return hops.length > 1 ? t("shell:session.hopPartsAt", { hop: hop.hop, ...values }) : t("shell:session.hopParts", values);
  });
}

/** The padlock's short label and what it says when pointed at: what its colour means, each
 *  hop's parts, and that the session is post-quantum throughout when the core says it is.
 *  `null` with nothing to say. */
export function exchangeIndicator(
  t: TFunction<"shell">,
  agreed: Agreed,
  legacy: readonly string[],
): { readonly tone: ExchangeTone; readonly label: string; readonly detail: string } | null {
  const tone = exchangeTone(agreed.hops, legacy);
  if (tone === null) return null;
  const parts = hopLines(t, agreed.hops);
  const throughout = agreed.throughout ? [t("shell:session.postQuantumThroughout")] : [];
  const detail = (meaning: string) => [meaning, ...parts, ...throughout].join("\n");
  switch (tone) {
    case "legacy":
      return {
        tone,
        label: t("shell:session.keyExchangeLegacy"),
        detail: detail(t("shell:session.keyExchangeLegacyDetail", { algorithms: legacy.join(", ") })),
      };
    case "classical":
      return {
        tone,
        label: t("shell:session.keyExchangeClassical"),
        detail: detail(t("shell:session.keyExchangeClassicalDetail")),
      };
    case "postQuantum":
      return {
        tone,
        label: t("shell:session.keyExchangePostQuantum"),
        detail: detail(t("shell:session.keyExchangePostQuantumDetail")),
      };
    default: {
      const unknown: never = tone;
      return unknown;
    }
  }
}
