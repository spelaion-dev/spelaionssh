// The string work a call does, counted instead of timed (SSH-272): a text filter's cost is the
// strings it searches and lowers, and a count is the same on any machine, where a runner's clock
// is not. The unit tests use it to show that a filter's work grows with the rows, not faster,
// and that it lowers nothing per row while the person types.

/** The `String.prototype` methods a filter's work goes through. */
const COUNTED = ["includes", "indexOf", "startsWith", "endsWith", "toLowerCase", "toLocaleLowerCase"];

/** Runs `call` and returns how many times it called each of the counted string methods, and
 *  their sum as `total`. `call` must be synchronous: nothing else runs while the methods are
 *  counted, and they are put back even when it throws. */
export function stringWork(call) {
  const counts = Object.fromEntries(COUNTED.map((name) => [name, 0]));
  const originals = COUNTED.map((name) => [name, String.prototype[name]]);
  for (const [name, original] of originals) {
    String.prototype[name] = function counted(...args) {
      counts[name] += 1;
      return original.apply(this, args);
    };
  }
  try {
    call();
  } finally {
    for (const [name, original] of originals) String.prototype[name] = original;
  }
  return { ...counts, total: Object.values(counts).reduce((sum, count) => sum + count, 0) };
}
