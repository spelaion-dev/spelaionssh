/** The strip of session tabs, empty until sessions open in tabs (SSH-23). It draws no tablist
 *  while there is no tab: an empty one is a list of nothing to assistive technology. */
export function TabStrip() {
  return <div className="tab-strip" />;
}
