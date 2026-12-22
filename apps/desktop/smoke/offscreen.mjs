// The tests never take the focus or show a window on the computer they run on (SSH-326): people
// use it meanwhile, and what they type or click would reach the app. Everything that starts the
// app for a test asks this module how.
//
// On Windows the app never shows its windows, nor lets them be activated, when
// SPELAION_E2E_OFFSCREEN is set (`src-tauri/src/windows.rs`); their pages are drawn as ever, and
// the one driven is told it has the focus (`drivers.mjs`). On Linux the virtual display of `xvfb-run` does it.
//
// SMOKE_SHOW_WINDOW=1 opens the windows on the screen, to watch a run: leave the mouse and the
// keyboard alone until it ends.

/** Whether whoever runs a test asked to watch it. */
export function showsWindow(env = process.env) {
  return env.SMOKE_SHOW_WINDOW === "1";
}

/** Whether the app started with `env` keeps its windows off the screen. */
export function isOffScreen(env) {
  return env.SPELAION_E2E_OFFSCREEN !== undefined;
}

/** `env` for an app a test starts: with its windows off the screen, unless asked otherwise. */
export function appEnv(env, platform = process.platform) {
  const { SPELAION_E2E_OFFSCREEN: _inherited, ...rest } = env;
  if (showsWindow(env)) return rest;
  if (platform === "win32") return { ...rest, SPELAION_E2E_OFFSCREEN: "1" };
  if (platform !== "linux") return rest;
  // GTK prefers Wayland where there is one (a desktop's, WSLg's): the window would open there,
  // not on xvfb-run's display.
  const { WAYLAND_DISPLAY: _wayland, ...x11 } = rest;
  return { ...x11, GDK_BACKEND: "x11" };
}

/** Why a test must not start the app here, or `null`: on Linux only a virtual display keeps its
 *  windows from the person's screen, and `xvfb-run` is known by the X authority file it makes. */
export function refusal(env = process.env, platform = process.platform) {
  if (platform !== "linux" || showsWindow(env) || /xvfb-run/.test(env.XAUTHORITY ?? "")) return null;
  return (
    "the app's windows would open on this screen and take the focus: run it under a virtual display " +
    "(xvfb-run -a npm run smoke), or set SMOKE_SHOW_WINDOW=1 to watch it."
  );
}

/** Why a measurement that needs its window on the screen must not start here, or `null`. Only
 *  Windows measures on a person's own screen by default: `flag` says they asked for it. */
export function measurementRefusal(what, flag, asked, platform = process.platform) {
  if (platform !== "win32" || asked) return null;
  return `${what}. Add ${flag} to run it, with nobody using the computer meanwhile.`;
}
