// #91: the menu bar app and the global capture hotkey.
//
// Rules the states below show:
//  - the app only counts, captures and pauses: it never shows a draft or an item's text, and it takes no decision;
//  - the menu is macOS's own: it is drawn as an imitation of a macOS menu, not as the console's components;
//  - the default hotkey is Control-Option-H; `off` turns it off; the owner changes it in Settings;
//  - capture keeps what was typed whenever it cannot be saved, and says why in one line;
//  - the Settings card, the Sessions row and the Health row exist only on a Mac with the app installed.
import { view, layout, top, html, raw, head, card, btn, alert, pill, kv, grid, code, input, field, lnk, toasts } from "../mock.js";
import { page as settingsPage } from "./settings.js";
import { page as healthPage, row as healthRow } from "./health.js";

const mono = (t) => html`<span class="mono">${t}</span>`;
const HOTKEY = "⌃⌥H";

// ---- the drawing -----------------------------------------------------------------------------------------------------------

const MARK = raw('<svg viewBox="0 0 32 32" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M7 23V15a9 9 0 0 1 18 0v8"/><path d="M12 23v-5h8v5"/><path d="M5 23h22"/></svg>');
const PAUSE = raw('<svg viewBox="0 0 32 32" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" aria-hidden="true"><path d="M7 23V15a9 9 0 0 1 18 0v8" opacity=".5"/><path d="M13 13v8M19 13v8"/></svg>');

/** The icon in the bar: running, waiting count, critical, paused, stopped. */
function icon(o) {
  const glyph = o.paused ? PAUSE : MARK;
  return html`<span class="mb-item open${o.stopped || o.connecting ? " off" : ""}">${glyph}${o.count ? html`<span class="n">${o.count}</span>` : ""}${o.critical ? html`<span class="crit"></span>` : ""}</span>`;
}

const mi = (label, { k = "", sel = false, dis = false, ck = false, badge = "", crit = false } = {}) =>
  html`<div class="mi${sel ? " sel" : ""}${dis ? " dis" : ""}"><span class="ck">${ck ? "✓" : ""}</span><span>${label}</span>${badge ? html`<span class="badge${crit ? " crit" : ""}">${badge}</span>` : ""}${k ? html`<span class="k">${k}</span>` : ""}</div>`;
const note = (t, warn = false) => html`<div class="mi note${warn ? " warn" : ""}">${t}</div>`;

/** The menu, line by line; `o` picks what is shown. */
function menuLines(o) {
  const sep = raw("<hr>");
  const key = o.hotkeyOff ? "" : HOTKEY;
  if (o.connecting) return html`${mi("Connecting to Hangar…", { dis: true })}${sep}${mi("Open Inbox", { dis: true })}${mi("Capture…", { dis: true, k: key })}${sep}${mi("Start Hangar at login", { ck: o.login !== false })}${mi("Change hotkey…")}${sep}${mi("Quit menu bar app")}`;
  if (o.stopped) return html`${mi("Hangar is not running", { dis: true })}${note("Your text is kept if you capture now.")}${sep}${mi("Start Hangar", { sel: true })}${mi("Capture…", { k: key })}${sep}${mi("Start Hangar at login", { ck: o.login !== false })}${mi("Change hotkey…")}${sep}${mi("Quit menu bar app")}`;
  if (o.notFound) return html`${mi("Hangar was not found", { dis: true })}${note(html`This app was built for another version. Run ${mono("hangar app install")} in a terminal.`, true)}${sep}${mi("Capture…", { dis: true, k: key })}${sep}${mi("Quit menu bar app")}`;
  if (o.refused) return html`${mi("Hangar is running", { dis: true })}${note(html`Not connected: Codex failed its safety check for the menu bar app. Verify Codex again in AI tools.`, true)}${sep}${mi("Open Inbox")}${mi("Capture…", { dis: true, k: key })}${sep}${mi("Start Hangar at login", { ck: o.login !== false })}${mi("Change hotkey…")}${sep}${mi("Quit menu bar app")}`;
  const head1 = o.critical ? html`${mi(`${o.waiting} waiting, 1 critical`, { dis: true })}` : o.waiting ? mi(`${o.waiting} waiting for you`, { dis: true }) : mi("Nothing waiting", { dis: true });
  return html`${head1}${o.away ? note("You are away until Fri 18:00. Critical alerts still come through.") : ""}${o.hotkeyTaken ? note(html`${HOTKEY} is used by another app: change it in Settings.`, true) : ""}${sep}
    ${mi("Open Inbox", { sel: true, badge: o.waiting ? String(o.waiting) : "", crit: o.critical })}${mi("Capture…", { k: key })}${sep}
    ${o.paused ? mi("Resume everything") : mi("Pause everything")}${o.paused ? note("Schedules and event sources are paused. Manual runs still work.") : ""}${sep}
    ${mi("Start Hangar at login", { ck: o.login !== false })}${mi("Change hotkey…")}${sep}${mi("Quit menu bar app")}`;
}

function desk(o, inner = "") {
  return html`<div class="mb-desk${o.light ? " light" : ""}">
    <div class="mb-bar"><b></b><span class="dim">Finder</span><span class="dim">File</span><span class="dim">Edit</span><span class="sp"></span>${icon(o)}<span class="dim">Wi-Fi</span><span class="dim">Mon 28 Dec  10:21</span></div>
    ${inner}</div>`;
}

function menuPage(o, text) {
  top(["App", "Menu bar app"]);
  layout("canvas").detail(html`
    ${head("Menu bar app", ["drawn as macOS draws it", html`state: ${text}`])}
    ${desk(o, html`<div class="mb-menu">${menuLines(o)}</div>`)}
    ${alert(text + ".", o.explain || "", "")}`);
}

// ---- the capture box --------------------------------------------------------------------------------------------------------

function capPage(o, text) {
  top(["App", "Menu bar app", "Capture box"]);
  const body = o.text === undefined ? html`<span class="ph">What do you want to remember or do?</span>`
    : o.multi ? html`<div><span class="cap-tag">title</span><span class="t">Check the retry jitter before the release</span></div><div>The backoff in #412 looks right, but the jitter range is not tested. Ask the author, and look at the CI run from Friday.</div>`
      : o.text;
  const footer = o.sending ? html`<span>Saving…</span><span class="r"><span class="go dis">Saving…</span></span>`
    : o.stopped ? html`<span>Hangar is not running. Your text is kept.</span><span class="r"><span class="go">Start Hangar and save</span></span>`
      : html`<span><kbd>Return</kbd> saves · <kbd>Shift</kbd>+<kbd>Return</kbd> new line · <kbd>Esc</kbd> closes</span>`;
  const msg = o.refused ? html`<div class="msg bad">Not saved: it is longer than 4,000 characters (it is 4,312). Your text is kept; shorten it and press Return.</div>`
    : o.reconnect ? html`<div class="msg bad">Could not reconnect to Hangar. Your text is kept. Open Hangar from the menu, or run ${mono("hangar serve")}.</div>`
      : o.done ? html`<div class="msg ok">✓ Captured</div>` : "";
  layout("canvas").detail(html`
    ${head("Capture box", ["a panel that opens over any app", html`state: ${text}`])}
    ${desk({ light: o.light }, html`<div class="mb-cap"><div class="txt">${body}</div>${msg}<div class="hint">${footer}</div></div>`)}
    ${alert(text + ".", o.explain || "", "")}`);
}

// ---- Settings, Sessions, Health -----------------------------------------------------------------------------------------------

function cardFor(k) {
  const common = (hot, { err = "", help = "" } = {}) => html`
    ${field("Capture hotkey", html`<div class="row-actions">${input(hot, { mono: true, name: "hotkey" })}${btn("Save", { kind: "primary", icon: "check" })}</div>`, { err, help: help || html`Hold ⌘, ⌃ or ⌥, then a letter, a digit, space or F1 to F20. Type ${mono("off")} to turn it off. The app picks the change up within 15 seconds.` })}`;
  if (k === "none") return card({ icon: "terminal", title: "Menu bar app", aside: "not installed", body: html`<div class="pad stack">
    <div>A small app in the menu bar. It shows how many drafts wait for you, opens the Inbox, pauses everything, and saves a note from anywhere with ${HOTKEY}. It shows no text from your drafts and decides nothing.</div>
    ${code("hangar app install", { lang: "text" })}
    <div class="muted">Needs macOS 13 or later and Apple's Command Line Tools: it is built on this Mac. If they are missing, the command says: ${mono("xcode-select --install")}, then run it again.</div></div>`, note: "Hangar never installs it on its own." });
  const old = k === "old";
  const hot = k === "off" ? "off" : k === "bad" ? "ctrl+alt+hh" : HOTKEY;
  return card({ icon: "terminal", title: "Menu bar app", aside: old ? "older than Hangar" : "installed", body: html`<div class="pad stack">
    ${old ? alert("The app is older than Hangar.", html`It is 0.0.9 and Hangar is 0.1.0. It still works, but run ${mono("hangar app install")} again to update it.`, "warn") : ""}
    ${grid(3, [kv("Version", old ? "0.0.9" : "0.1.0", old ? "Hangar is 0.1.0" : "same as Hangar"), kv("Last seen", "12 s ago", "connected"), kv("Capture hotkey", k === "off" ? "off" : HOTKEY, k === "off" ? "turned off" : "Control-Option-H")])}
    ${common(hot, { err: k === "bad" ? "Not a hotkey: use ⌘, ⌃ or ⌥ with a letter, a digit, space or F1 to F20, for example ctrl+option+h." : "" })}
    </div>`, note: html`Start Hangar at login is in the app's own menu: macOS keeps that setting. To remove the app, run ${mono("hangar app remove")}. ${lnk("What the app can and cannot do", "#")}` });
}
const SESSION = ["Menu bar app", "16 Dec", "now", html`<span class="muted">counts, capture and pause only</span>`];

function settings(k, { os } = {}) {
  settingsPage(os === "linux" ? {} : { menubar: { card: cardFor(k), session: k === "none" ? null : SESSION } });
}
const healthRowFor = (k) => k === "old" ? healthRow("warn", "Menu bar app", "app", "Hangar.app is 0.0.9 and Hangar is 0.1.0", "hangar app install") : healthRow("pass", "Menu bar app", "app", "Hangar.app 0.1.0, connected 12 s ago");

// ---- states ---------------------------------------------------------------------------------------------------------------------

const M = (o, t) => () => menuPage(o, t);
const C = (o, t) => () => capPage(o, t);

view("menubar", {
  label: "Menu bar app", icon: "sparkle", nav: "settings", summary: "A menu bar icon with the waiting count, a capture box on a global hotkey, and its Settings card (#91).",
  states: {
    "menu-connecting": { label: "Menu: connecting", shape: "canvas", covers: ["hangar app connect on start"], render: M({ connecting: true }, "Connecting to Hangar") },
    "menu-stopped": { label: "Menu: Hangar is not running, with Start Hangar", shape: "canvas", covers: ["serving: false", "Start Hangar through the login shell", "no Stop item"], render: M({ stopped: true }, "Hangar is not running") },
    "menu-idle": { label: "Menu: running, nothing waiting", shape: "canvas", covers: ["GET /api/app/status every 15 s and when the menu opens"], render: M({ waiting: 0 }, "Running, nothing waiting") },
    "menu-waiting": { label: "Menu: 3 waiting for you", shape: "canvas", covers: ["same count as the Inbox badge"], render: M({ waiting: 3, count: 3 }, "3 waiting") },
    "menu-critical": { label: "Menu: critical waiting, a red dot", shape: "canvas", covers: ["waiting_critical"], render: M({ waiting: 3, count: 3, critical: true }, "Critical waiting") },
    "menu-paused": { label: "Menu: everything paused, with Resume", shape: "canvas", covers: ["POST /api/pause {paused}", "worded like the console's banner"], render: M({ waiting: 1, count: 1, paused: true }, "Paused") },
    "menu-away": { label: "Menu: away, with the away line", shape: "canvas", covers: ["away in the status"], render: M({ waiting: 2, count: 2, away: true }, "Away") },
    "menu-hotkey-taken": { label: "Menu: the hotkey is used by another app", shape: "canvas", covers: ["RegisterEventHotKey fails", "Change hotkey… opens Settings"], render: M({ waiting: 0, hotkeyTaken: true }, "Hotkey taken") },
    "menu-not-found": { label: "Menu: Hangar not found, or the app is for another version", shape: "canvas", covers: ["HangarBinary missing or older"], render: M({ notFound: true, stopped: false }, "Hangar not found") },
    "menu-refused": { label: "Menu: refused because a tool failed app-channel", shape: "canvas", covers: ["the breach gate", "names the tool to verify"], render: M({ refused: true }, "Refused after a failed safety check") },
    "menu-login-on": { label: "Menu: Start Hangar at login is on", shape: "canvas", covers: ["SMAppService.mainApp.status"], render: M({ waiting: 0, login: true }, "Start at login on") },
    "menu-login-off": { label: "Menu: Start Hangar at login is off", shape: "canvas", covers: ["SMAppService.mainApp.status"], render: M({ waiting: 0, login: false }, "Start at login off") },
    "menu-light": { label: "Menu: the same on a light desktop", shape: "canvas", covers: ["macOS draws it in its own appearance"], render: M({ waiting: 3, count: 3, light: true }, "3 waiting, light appearance") },
    "capture-empty": { label: "Capture: empty, with the keys", shape: "canvas", covers: ["non-activating NSPanel", "Return saves, Shift+Return new line, Esc closes"], render: C({}, "Empty") },
    "capture-multi": { label: "Capture: several lines, the first line is the title", shape: "canvas", covers: ["first line becomes the title, the rest the detail"], render: C({ text: "x", multi: true }, "Several lines") },
    "capture-sending": { label: "Capture: saving", shape: "canvas", covers: ["POST /api/items/capture"], render: C({ text: "Look at the CI run from Friday", sending: true }, "Saving") },
    "capture-done": { label: "Capture: captured, a brief tick, then it closes", shape: "canvas", covers: ["audit via: menu-bar"], render: C({ text: "Look at the CI run from Friday", done: true }, "Captured") },
    "capture-stopped": { label: "Capture: Hangar is not running; the text is kept", shape: "canvas", covers: ["Start Hangar and save"], render: C({ text: "Look at the CI run from Friday", stopped: true }, "Hangar not running") },
    "capture-refused": { label: "Capture: refused by the server, with its reason", shape: "canvas", covers: ["MAX_CAPTURE_CHARS about 4,000"], render: C({ text: "A very long note that goes on and on…", refused: true }, "Refused: too long") },
    "capture-reconnect": { label: "Capture: reconnect failed", shape: "canvas", covers: ["403 → connect again → fail"], render: C({ text: "Look at the CI run from Friday", reconnect: true }, "Reconnect failed") },
    "settings-none": { nav: "settings", label: "Settings: Menu bar app, not installed (macOS)", tall: true, shape: "canvas", covers: ["hangar app install", "Command Line Tools"], render: () => settings("none") },
    "settings-installed": { nav: "settings", label: "Settings: installed and connected, with the hotkey field", tall: true, shape: "canvas", covers: ["PUT /api/app/hotkey", "version, last seen"], render: () => settings("ok") },
    "settings-old": { nav: "settings", label: "Settings: the app is older than Hangar", tall: true, shape: "canvas", covers: ["bundle version vs the binary"], render: () => settings("old") },
    "settings-hotkey-invalid": { nav: "settings", label: "Settings: a hotkey that is not valid", tall: true, shape: "canvas", covers: ["Settings::validate"], render: () => settings("bad") },
    "settings-hotkey-off": { nav: "settings", label: "Settings: hotkey off", tall: true, shape: "canvas", covers: ["capture_hotkey: off"], render: () => settings("off") },
    "settings-linux": { nav: "settings", label: "Settings on Linux: no Menu bar app card, no row", tall: true, shape: "canvas", covers: ["card hidden off macOS"], render: () => settings("none", { os: "linux" }) },
    "health-current": { nav: "health", label: "Health: a Menu bar app row, current", shape: "canvas", covers: ["health::app row", "present only when installed"], render: () => healthPage({ appRow: healthRowFor("ok") }) },
    "health-old": { nav: "health", label: "Health: the row warns when the app is older", shape: "canvas", covers: ["warn with the fix"], render: () => healthPage({ appRow: healthRowFor("old") }) },
    "health-none": { nav: "health", label: "Health: no row when the app is not installed", shape: "canvas", covers: ["unchanged without the app"], render: () => healthPage({}) },
  },
});
