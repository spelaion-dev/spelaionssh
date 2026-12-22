// How a window follows the agents' calls waiting for the person's approval (ADR-034). It goes
// through the generated commands and events, which Node loads too: tested in scripts/.
import { type ApprovalRequestItem_Serialize, commands, events } from "./bindings.ts";
import { followChanges } from "./follow.ts";

/** Gives `apply` the calls waiting, as the core lists them: once this window listens, so that a
 *  call asked or ended while it was starting to is not missed, and again whenever the core says
 *  they changed. Returns what stops following. */
export function followApprovals(apply: (waiting: readonly ApprovalRequestItem_Serialize[]) => void): () => void {
  return followChanges((changed) => events.approvalsChanged.listen(changed), commands.waitingApprovals, apply);
}
