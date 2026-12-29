// The system's own request to close a window (Alt+F4, the taskbar's or the window manager's
// Close), sent to a window of the app found by its title (SSH-414). It does not go through the
// page, which may have died: that is what the step that uses it checks. It shows nothing and takes
// no focus: the window may be hidden (`offscreen.mjs`), so its process's `MainWindowHandle` is not
// asked.
import { execFileSync } from "node:child_process";

/** Posts WM_CLOSE to the top level windows titled `SMOKE_TITLE` of the process `SMOKE_PID`, and
 *  says how many there were. */
const ON_WINDOWS = `
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class SmokeClose {
  delegate bool Each(IntPtr window, IntPtr extra);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr extra);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
  public static int Ask(uint process, string title) {
    int asked = 0;
    EnumWindows((window, extra) => {
      uint owner;
      GetWindowThreadProcessId(window, out owner);
      if (owner != process) return true;
      var text = new StringBuilder(300);
      GetWindowText(window, text, text.Capacity);
      if (text.ToString() == title && PostMessage(window, 0x0010, IntPtr.Zero, IntPtr.Zero)) asked++;
      return true;
    }, IntPtr.Zero);
    return asked;
  }
}
'@
[SmokeClose]::Ask([uint32]$env:SMOKE_PID, $env:SMOKE_TITLE)
`;

/** Sends WM_DELETE_WINDOW to the windows titled `SMOKE_TITLE` of the X display, which `xvfb-run`
 *  made for the test, and says how many there were. */
const ON_LINUX = `
import ctypes, os
x = ctypes.CDLL("libX11.so.6")
ulong, pointer = ctypes.c_ulong, ctypes.c_void_p
class Message(ctypes.Structure):
    _fields_ = [("type", ctypes.c_int), ("serial", ulong), ("send_event", ctypes.c_int), ("display", pointer),
                ("window", ulong), ("message_type", ulong), ("format", ctypes.c_int), ("l", ctypes.c_long * 5)]
class Event(ctypes.Union):
    _fields_ = [("message", Message), ("pad", ctypes.c_long * 24)]
x.XOpenDisplay.restype = pointer
x.XDefaultRootWindow.argtypes, x.XDefaultRootWindow.restype = [pointer], ulong
x.XInternAtom.argtypes, x.XInternAtom.restype = [pointer, ctypes.c_char_p, ctypes.c_int], ulong
x.XQueryTree.argtypes = [pointer, ulong, ctypes.POINTER(ulong), ctypes.POINTER(ulong), ctypes.POINTER(ctypes.POINTER(ulong)), ctypes.POINTER(ctypes.c_uint)]
x.XFetchName.argtypes = [pointer, ulong, ctypes.POINTER(ctypes.c_char_p)]
x.XSendEvent.argtypes = [pointer, ulong, ctypes.c_int, ctypes.c_long, ctypes.POINTER(Event)]
x.XCloseDisplay.argtypes = [pointer]
display = x.XOpenDisplay(None)
root, parent, children, count = ulong(), ulong(), ctypes.POINTER(ulong)(), ctypes.c_uint()
x.XQueryTree(display, x.XDefaultRootWindow(display), ctypes.byref(root), ctypes.byref(parent), ctypes.byref(children), ctypes.byref(count))
asked = 0
for i in range(count.value):
    name = ctypes.c_char_p()
    x.XFetchName(display, children[i], ctypes.byref(name))
    if name.value != os.environ["SMOKE_TITLE"].encode():
        continue
    event = Event()
    event.message.type = 33
    event.message.window = children[i]
    event.message.message_type = x.XInternAtom(display, b"WM_PROTOCOLS", 0)
    event.message.format = 32
    event.message.l[0] = x.XInternAtom(display, b"WM_DELETE_WINDOW", 0)
    x.XSendEvent(display, children[i], 0, 0, ctypes.byref(event))
    asked += 1
x.XCloseDisplay(display)
print(asked)
`;

/** Asks the window titled `title` to close, as the system does. `pid` is the app's process, which
 *  only Windows needs: there other programs' windows are on the same desktop. */
export function askToClose(title, { pid, env = process.env, platform = process.platform } = {}) {
  const run = (command, args) => execFileSync(command, args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], timeout: 60_000, windowsHide: true, env: { ...env, SMOKE_TITLE: title, SMOKE_PID: String(pid) } });
  const said =
    platform === "win32"
      ? run("powershell", ["-NoProfile", "-NonInteractive", "-EncodedCommand", Buffer.from(ON_WINDOWS, "utf16le").toString("base64")])
      : run("python3", ["-c", ON_LINUX]);
  if (Number(said.trim()) !== 1) throw new Error(`${said.trim() || "no"} windows titled "${title}" were asked to close, not one`);
}
