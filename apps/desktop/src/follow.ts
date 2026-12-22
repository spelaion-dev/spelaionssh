// How the page follows something the core keeps and announces only as "changed" (a run of the
// command runner, the approvals waiting). No window needed, so it is tested in scripts/.

/**
 * Calls `read` once `listen` has registered, and again at every change it hears. For a read that
 * something else asks for too, or whose every answer counts (the tabs moved to a window are given
 * once); `followChanges` is for the rest.
 *
 * `listen` resolves to what stops it. Returns what stops following.
 */
export function onceListening(listen: (changed: () => void) => Promise<() => void>, read: () => void): () => void {
  let live = true;
  const listening = listen(read);
  void listening.then(() => {
    if (live) read();
  });
  return () => {
    live = false;
    void listening.then((stop) => stop());
  };
}

/**
 * Keeps the page on what `read` gives: read once `listen` has registered, and again at every
 * change it hears. A change made before that was announced to nobody here, since registering a
 * listener is itself a question to the core, and that read is what shows it.
 *
 * Reads overlap, and their answers can arrive in another order: one asked before an answer
 * already applied is older, and is dropped. An answer is not dropped only because a newer one
 * was asked for, so what is shown keeps up while changes keep coming.
 *
 * `read` gives `undefined` when the core refuses, which changes nothing. `listen` resolves to
 * what stops it. Returns what stops following.
 */
export function followChanges<T>(
  listen: (changed: () => void) => Promise<() => void>,
  read: () => Promise<T | undefined>,
  apply: (now: T) => void,
): () => void {
  let live = true;
  let asked = 0;
  let applied = 0;
  const ask = () => {
    asked += 1;
    const mine = asked;
    void read().then((now) => {
      if (!live || now === undefined || mine < applied) return;
      applied = mine;
      apply(now);
    });
  };
  const stop = onceListening(listen, ask);
  return () => {
    live = false;
    stop();
  };
}
