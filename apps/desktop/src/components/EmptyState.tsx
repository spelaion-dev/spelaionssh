import { Icon, type IconName } from "./Icons";

/** Centered in its region: an optional icon, a one-line title and one sentence
 *  (docs/ui-guidelines.md, "Empty states"). The texts arrive translated. */
export function EmptyState({ icon, title, text }: { icon?: IconName; title: string; text: string }) {
  return (
    <div className="empty">
      {icon && <Icon name={icon} size="xl" />}
      <p className="empty-title">{title}</p>
      <p className="empty-text">{text}</p>
    </div>
  );
}
