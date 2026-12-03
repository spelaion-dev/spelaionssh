// The known hosts page's logic that needs no window (SSH-132, AUTH-7): which lines go in which
// part of the page, and the search over them. The core reads and writes every file; nothing
// here decides what is trusted, only what is shown where.
import type { HostLineItem_Serialize, HostsFileItem_Serialize, KnownHostsItem_Serialize } from "./bindings";

export type HostLine = HostLineItem_Serialize;

/** A line with the file it is in. */
export type PlacedLine = { readonly file: string; readonly line: HostLine };

/** What the page shows, each part already searched. */
export type KnownHostsPage = {
  /** The app's own keys: removable. */
  readonly accepted: readonly HostLine[];
  /** The app's own `@cert-authority` lines: removable. */
  readonly authorities: readonly HostLine[];
  /** Every file's `@revoked` lines, read-only. */
  readonly revoked: readonly PlacedLine[];
  /** The person's file and each team folder's, read-only, without their revoked lines. */
  readonly readOnly: readonly { readonly file: HostsFileItem_Serialize; readonly kind: "user" | "team"; readonly lines: readonly HostLine[] }[];
  /** The app's own file: where every change goes. */
  readonly appFile: string;
};

/** Whether `line` matches every word of `query` in its hosts, type, fingerprint or line. */
export function matches(line: HostLine, query: string): boolean {
  const words = query.toLowerCase().split(/\s+/).filter((word) => word !== "");
  if (words.length === 0) return true;
  const text = [line.hosts ?? "", line.algorithm ?? "", line.fingerprint ?? "", line.text].join(" ").toLowerCase();
  return words.every((word) => text.includes(word));
}

/** The page for `listing`, searched with `query`. */
export function pageOf(listing: KnownHostsItem_Serialize, query: string): KnownHostsPage {
  const shown = (line: HostLine) => matches(line, query);
  const app = listing.app.lines.filter(shown);
  const files: { file: HostsFileItem_Serialize; kind: "user" | "team" }[] = [
    ...(listing.user ? [{ file: listing.user, kind: "user" as const }] : []),
    ...listing.teams.map((file) => ({ file, kind: "team" as const })),
  ];
  return {
    accepted: app.filter((line) => line.kind === "key" || line.kind === "unknown"),
    authorities: app.filter((line) => line.kind === "certAuthority"),
    revoked: [listing.app, ...files.map((f) => f.file)].flatMap((file) =>
      file.lines.filter((line) => line.kind === "revoked" && shown(line)).map((line) => ({ file: file.file, line })),
    ),
    readOnly: files.map(({ file, kind }) => ({
      file,
      kind,
      lines: file.lines.filter((line) => line.kind !== "revoked" && shown(line)),
    })),
    appFile: listing.app.file,
  };
}
