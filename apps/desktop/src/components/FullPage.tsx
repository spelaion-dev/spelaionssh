// The full page archetype, as SpelaionDB draws it (its ADR-100 point 5; docs/ui-guidelines.md,
// "Full pages"): what the activity bar opens in place of the side panel and the workspace (the
// MCP agents page). It draws only: a header with the title, one sentence of what the page is for
// and the page's state at the right when it has one; soft banners; and `--line` panels without
// shadow, each with a header holding its title and at most one action.

import type { ReactNode } from "react";
import { Icon } from "./Icons";

export function PageHeader({ titleId, title, description, state }: { titleId: string; title: string; description: string; state?: ReactNode }) {
  return (
    <header className="page-header">
      <div className="page-heading">
        <h1 id={titleId}>{title}</h1>
        <p className="page-description">{description}</p>
      </div>
      {state && <div className="page-state">{state}</div>}
    </header>
  );
}

/** A state of the whole page until it is resolved: a risk (`warning`) or a failure (`danger`),
 *  with its icon and its sentence. */
export function PageBanner({ tone, role, children }: { tone: "warning" | "danger"; role: "status" | "alert"; children: ReactNode }) {
  return (
    <div className={`page-banner page-banner-${tone}`} role={role}>
      <Icon name={tone === "danger" ? "error" : "warning"} />
      <p className="page-banner-text">{children}</p>
    </div>
  );
}

/** A `--line` panel with its header: the title (an `h2`) and at most one action at the right.
 *  `as` keeps a landmark's meaning (an `aside`); its title names it. */
export function PagePanel({
  title,
  titleId,
  action,
  as: Tag = "section",
  className,
  children,
}: {
  title: string;
  titleId: string;
  action?: ReactNode;
  as?: "section" | "aside";
  className?: string;
  children: ReactNode;
}) {
  return (
    <Tag className={className ? `page-panel ${className}` : "page-panel"} aria-labelledby={titleId}>
      <div className="page-panel-header">
        <h2 id={titleId}>{title}</h2>
        {action}
      </div>
      {children}
    </Tag>
  );
}
