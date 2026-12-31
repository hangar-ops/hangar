// #89: export an automation as one YAML bundle, and import one from another home.
//
// Rules the states below show:
//  - one bundle holds one automation, with the skills, guidelines, pack definitions and actions it uses;
//  - an export is read from the files as written: no profile value, run, draft, state or secret is ever in it, and a
//    secret-like value stops the export (the file, line and rule are named, never the value);
//  - an import writes nothing until accepted, and the automation arrives paused;
//  - every grant has its own tick; a grant left unticked is left out of the file;
//  - programs that run as the owner have a red block, a tick each, and no "tick all";
//  - evals are left out unless the owner opts in; earned auto, autopilot and send-after arrive unticked;
//  - a clash never overwrites: it keeps the bundle's copy as a local one, uses the home's, or adds `<id>-2`.
import { view, layout, top, html, head, card, btn, alert, pill, tag, kv, grid, tbl, fold, dialog, toasts, check, diff, ic, dhead, lnk, input, code, skelRows, checkRing, checkPill, field } from "../mock.js";

const mono = (t) => html`<span class="mono">${t}</span>`;
const ID = "issue-watch";
const FILE = `${ID}.hangar.yaml`;
const OUT = `~/Hangar/exports/${ID}-20261228-1015.hangar.yaml`;

// ---- the automation page this lives on --------------------------------------------------------------------------------

function autoPage(inner, o = {}) {
  top(["Build", "Automations", o.imported ? "Issue watch" : "Lumen pull-request review"]);
  const { list, detail } = layout("split", { sel: !o.none });
  const rows = o.imported
    ? html`<div class="row on"><span class="ring hollow"></span><a href="#">Issue watch</a><span class="age">now</span></div><div class="row"><span class="ring ok"></span><a href="#">Lumen pull-request review</a><span class="age">14m</span></div><div class="row"><span class="ring ok"></span><a href="#">Lumen CI watch</a><span class="age">18m</span></div>`
    : html`<div class="row on"><span class="ring ok"></span><a href="#">Lumen pull-request review</a><span class="age">14m</span></div><div class="row"><span class="ring ok"></span><a href="#">Lumen CI watch</a><span class="age">18m</span></div><div class="row"><span class="ring warn"></span><a href="#">Lumen discussions</a><span class="age">2h</span></div>`;
  list(html`<div class="list-head">${btn("New…", { icon: "plus", cls: "sm" })}${btn("Import…", { icon: "download", cls: "sm" })}</div><div class="rows">${rows}</div>`);
  if (o.imported) {
    detail(html`
      ${dhead(html`${checkPill("warn")}${tag("event")}${pill("paused", "warn")}`, html`${btn("Export…", { icon: "ext" })}${btn("Check health", { icon: "pulse" })}${btn("Resume", { kind: "primary", icon: "play" })}`, { href: "#", label: "Automations" })}
      ${head("Issue watch", ["on new issues", "Claude Code · sonnet"], "Reads each new issue, says whether it is a duplicate, and drafts a short comment.")}
      ${o.undoCard || ""}
      <div class="two"><div class="stack">${o.cards || ""}</div><div class="stack">
        ${card({ icon: "layers", title: "Knowledge", body: tbl(["Pack", "State"], [[lnk("Project docs", "#"), html`<span class="warn">waits for Reindex</span>`]]) })}
      </div></div>`);
  } else {
    detail(html`
      ${dhead(html`${checkPill("pass")}${tag("event")}`, html`${btn("Export…", { icon: "ext" })}${btn("Check health", { icon: "pulse" })}${btn("Pause", { icon: "pause" })}${btn("Run", { kind: "primary", icon: "play" })}`, { href: "#", label: "Automations" })}
      ${head("Lumen pull-request review", ["on pull request events", "Claude Code · opus"], "Reviews each pull request: checks it, then drafts a short reply for me to approve.")}
      <div class="two"><div class="stack">${card({ icon: "send", title: "Permissions", body: tbl(["Action", "Policy"], [["Comment on a GitHub PR", "never"], ["Reply on the dev list", "approve"]]) })}</div><div class="stack">${card({ icon: "layers", title: "Knowledge", body: tbl(["Pack", "Trust"], [[lnk("Lumen repository", "#"), "high"]]) })}</div></div>`);
  }
  if (inner) inner();
}

const A = (fn, o = {}) => () => autoPage(fn, o);

// ---- export --------------------------------------------------------------------------------------------------------------

const GOES_IN = [
  [mono("automation.yaml"), "and the runbook"],
  [mono("skills/triage-issue/"), "its own skill, 2 files"],
  [mono("guidelines/learned.md"), "what it learned from your decisions"],
  [html`${mono("decision_table")} in automation.yaml`, "3 rules in your own words, made from your decisions"],
  [mono("bin/list-issues.py"), "a program it ships (runs as you)"],
];
const SHARED_IN = [
  ["Skill", mono("check-duplicates"), "global, used by 3 automations"],
  ["Guideline", mono("issue-voice"), "global"],
  ["Knowledge pack", mono("project-docs"), "its definition only, never its index or sources"],
  ["Action", mono("github-comment"), "its entry in actions.yaml"],
];

function exportBody(o = {}) {
  return html`<div class="stack">
    <div class="muted">One file you can keep, send or import into another Hangar. It is made from the files as you wrote them.</div>
    <div class="exp-cols">
      <div class="exp-box"><b>Goes in</b>
        <ul>${GOES_IN.map(([a, b]) => html`<li>${a} <span class="muted">${b}</span></li>`)}</ul>
        <div class="muted">From the rest of the home:</div>
        <ul>${SHARED_IN.map(([k, a, b]) => html`<li>${k} ${a} <span class="muted">${b}</span></li>`)}</ul>
      </div>
      <div class="exp-box never"><b>Named, never included</b>
        <ul><li>Connector <span class="mono">github</span> at level <span class="mono">read</span>, by name only</li><li>Profile key <span class="mono">email</span>, never its value</li><li>The AI tool it asks for: <span class="mono">claude</span></li></ul>
        <b>Never goes in</b>
        <ul><li>Runs, drafts, items and counts</li><li>Your profile values and secrets</li><li>Connector tool lists and checks</li><li>Anything under <span class="mono">state/</span></li></ul>
      </div>
    </div>
    <div class="imp-row off">${check("", false)}<div class="imp-what"><b>Include its evals</b><div class="sub2">Left out by default: evals keep the text of real events. Tick this only if you have read them.</div></div></div>
    ${o.home ? alert("One path names your user folder.", html`${mono("capabilities.paths")} in ${mono("automation.yaml")} has ${mono("/Users/sam/src/lumen")}. ${mono("~/src/lumen")} travels better. It is kept as written, and the file lists it as a path that only exists on your machine.`, "warn") : ""}
    <div class="muted">9 files · 6.4 KB of 1 MiB · written to ${mono("~/Hangar/exports/")}. The text is checked for secrets first.</div>
  </div>`;
}

function exportDialog(o = {}) {
  dialog("Export Lumen pull-request review", exportBody(o), html`${btn("Cancel", { kind: "quiet" })}${btn(o.home ? "Export anyway" : "Export", { kind: "primary", icon: "ext" })}`, { icon: "ext", wide: true });
}

function exportDone() {
  dialog("Exported", html`<div class="stack">
    ${alert("Saved, with no secret in it.", html`The file is on this computer only. Nothing was sent anywhere.`, "ok")}
    <div class="kv"><small>Written to</small><b class="mono">${OUT}</b></div>
    ${grid(3, [kv("Files", "9", "6.4 KB"), kv("Needs from the other home", "1 connector, 1 profile key", "github, email"), kv("Paths only on this machine", "1", "~/src/lumen")])}
    <div class="muted">Import it on another Hangar with Import… on Automations, by dropping it on the list, or with ${mono(`hangar import ${FILE}`)}. Nothing runs there until it is accepted.</div>
  </div>`, html`${btn("Copy path", { kind: "quiet", icon: "copy" })}${btn("Done", { kind: "quiet" })}${btn("Download", { kind: "primary", icon: "download" })}`, { icon: "check" });
}

function exportRefused(kind) {
  const R = {
    secret: ["A secret-like value stopped the export.", html`${mono("automations/pr-review/skills/check-pr/references/api.md")}, line 14, matches the rule <b>an authorization header</b>. The value is not shown here. Take it out of the file (use a connector or a Hangar-run tool for the credential), then export again.`, "automations/pr-review/skills/check-pr/references/api.md:14", "authorization header"],
    symlink: ["A link in the folder stopped the export.", html`${mono("automations/pr-review/bin/latest")} is a symbolic link. A bundle holds text only, and a link could point outside the folder. Replace it with a real file or remove it.`],
    binary: ["A file that is not text stopped the export.", html`${mono("automations/pr-review/skills/check-pr/logo.png")} is binary. A bundle holds UTF-8 text only. Remove the file from the skill folder, or keep it outside the home.`],
    size: ["The bundle would be too big.", html`It comes to 1.4 MiB; a bundle may hold at most 1 MiB and 256 files. The largest file is ${mono("automations/pr-review/skills/check-pr/references/api.md")} (612 KB). Cut it down, or keep it as a knowledge source instead.`],
    load: ["This automation does not load, so it is not exported.", html`${mono("automations/pr-review/automation.yaml")}: unknown field <code>schedul</code> at line 4. An export is imported the same way, so it has to load first. Fix it in Health, then export again.`],
  }[kind];
  dialog("Export Lumen pull-request review", html`<div class="stack">
    ${alert(R[0], R[1], "bad")}
    ${R[2] ? grid(2, [kv("Where", mono(R[2])), kv("Rule", R[3], "the value is never shown or written")]) : ""}
    <div class="muted">Nothing was written.</div></div>`, html`${btn("Close", { kind: "quiet" })}${kind === "load" ? btn("Open Health", { kind: "primary", icon: "pulse" }) : btn("Open the file", { kind: "primary", icon: "edit" })}`, { icon: "ext", wide: true });
}

// ---- import: before the review ------------------------------------------------------------------------------------------

function dropOverlay() {
  document.getElementById("main").insertAdjacentHTML("beforeend", String(html`<div class="imp-drop"><div>${ic("download")}<b>Drop the file to review it</b><span class="muted">Nothing is imported until you accept it. The automation arrives paused.</span></div></div>`));
}

function reading() {
  dialog("Import an automation", html`<div class="stack"><div class="muted">Reading ${mono(FILE)}… It is checked as text first. Nothing is written.</div>${skelRows(3)}</div>`, html`${btn("Cancel", { kind: "quiet" })}${btn("Import paused", { kind: "primary", icon: "check", disabled: true })}`, { icon: "download", wide: true });
}

const REFUSALS = {
  "not-bundle": ["This is not a Hangar bundle.", "The file is valid text but has no hangar_bundle line. A bundle comes from Export… on an automation.", "notes.yaml"],
  newer: ["It was made by a newer Hangar.", "The bundle is version 2 and this Hangar reads version 1. Update Hangar, then import it again. Nothing was read past that line.", FILE],
  big: ["The file is too big.", "A bundle may hold at most 1 MiB and 256 files; this one is 3.2 MiB. It was not read.", FILE],
  path: ["A file inside it has a name that is not allowed.", html`The bundle names ${mono("skills/check/../../../hangar.yaml")}. Names inside a bundle use letters, digits, dots, dashes and underscores only, with no .. and no leading dot. Nothing was written.`, FILE],
  hidden: ["It holds hidden characters.", html`${mono("skills/triage-issue/SKILL.md")}, line 6, has a character that does not show (a right-to-left override). Text like that can hide what an instruction really says, so the file is refused whole.`, FILE],
  load: ["The automation in it does not load.", html`${mono("automation.yaml")}, line 9: unknown field <code>triger</code>. Fix it in the file, or ask whoever made it. Nothing was written.`, FILE],
};

function refused(k) {
  const [t, text, name] = REFUSALS[k];
  dialog("Import an automation", html`<div class="stack">${alert(t, text, "bad")}<div class="muted">File: ${mono(name)}. Nothing was imported.</div></div>`, html`${btn("Close", { kind: "quiet" })}${btn("Choose another file", { kind: "primary", icon: "download" })}`, { icon: "download" });
}

// ---- the review ----------------------------------------------------------------------------------------------------------

/** One thing to tick. `on` is the tick, `off` marks a grant that arrives unticked, `need` a required one. */
const imp = (title, sub, { on = true, disabled = false, need = false, right = "" } = {}) =>
  html`<div class="imp-row${on ? "" : " off"}${need ? " need" : ""}">${check("", on, { a: disabled ? { disabled: "" } : {} })}<div class="imp-what"><b>${title}</b>${sub ? html`<div class="sub2">${sub}</div>` : ""}</div>${right}</div>`;

const sec = (title, note, body) => html`<div class="imp-sec"><h4>${title} <span class="muted">${note}</span></h4>${body}</div>`;

const choice = (name, opts) => html`<div class="imp-choice">${opts.map(([label, note, on]) => html`<label class="radio${on ? " on" : ""}"><input type="radio" name="${name}"${on ? html` checked` : ""}><i></i><span><b>${label}</b>${note ? html`<div class="sub2 muted">${note}</div>` : ""}</span></label>`)}</div>`;

function reviewBody(o = {}) {
  const t = o.ticks || {};
  const on = (k, d = true) => (k in t ? t[k] : d);
  const runs = o.runsOn !== false;
  const clash = o.clash;
  return html`<div class="stack">
    <div class="muted">From ${mono(FILE)} · made by Hangar 0.1.0 on 28 Dec 2026, 10:15. Nothing has been written.</div>
    <div class="imp-id">${field("Its id here", input(clash ? `${ID}-2` : ID, { mono: true, name: "id" }), { help: clash ? html`${mono(ID)} is already used here, so Hangar suggests ${mono(`${ID}-2`)}. Nothing is overwritten; you can change it.` : "Hangar picks the folder: automations/" + ID + "/. You can change the id." })}</div>
    ${alert("It arrives paused. Nothing starts until you resume it.", html`Once resumed it starts on: a program it ships polls for new issues every 15 minutes (${mono("first_poll: skip")}, so issues that exist already are not run). Resuming is a separate click, after you have read this.`, "info")}

    ${sec("What it may reach", "tick each one; one left unticked is left out of the file", html`<div class="stack tight">
      ${imp("Host", html`${mono("api.github.com")}`, { on: on("host") })}
      ${imp("Program, sandboxed", html`${mono("gh")} may run, inside the sandbox`, { on: on("prog") })}
      ${imp("Folder", html`${mono("~/src/lumen")} · read and write`, { on: on("path"), right: pill("not on this machine", "warn") })}
      ${imp("Secret folder", html`${mono("~/.config/gh")} · read`, { on: on("secret") })}
      ${imp("Connector", html`${mono("github")} at level ${mono("read")}`, { on: on("conn"), right: o.noConn ? pill("not set up here", "bad") : "" })}
      ${imp("Action: Comment on a GitHub PR", html`${mono("github-comment")} may be drafted. Each draft waits for you.`, { on: on("pol") })}
      <div class="imp-rung">${imp("…and goes alone (auto)", "Earned on the other home's runs, so it arrives unticked.", { on: on("auto", false) })}</div>
      ${imp("Any other action", html`${mono("default: approve")}: may be drafted, waits for you`, { on: on("def") })}
      ${imp("Autopilot", html`${mono("github-comment")} sends on its own after 10 minutes. Earned on the other home's runs.`, { on: on("ap", false) })}
      ${imp("Send after", html`${mono("github-comment")} goes after 24 hours if you have not decided. Earned on the other home's runs.`, { on: on("sa", false) })}
      ${imp("Contract", "links only to github.com · at most 4000 characters", { on: on("contract") })}
    </div>`)}

    ${sec("Knowledge", "a pack waits for Reindex: nothing is read, pulled or indexed until you click it", html`<div class="stack tight">
      ${imp(html`Project docs ${mono("project-docs")}`, html`Reads the folder ${mono("~/src/lumen/docs")} (read only). Refreshes with git on ${mono("0 */6 * * *")}. Trust medium. ${clash ? html`<div class="warn">Differs from your pack ${mono("project-docs")}: that one has a different folder.</div>` : ""}`, { on: on("pack"), right: pill("waits for Reindex", "info") })}
      ${clash ? choice("pack", [["Use yours", html`Keep your ${mono("project-docs")}. Usually the same project at a path on this machine.`, true], [`Add it as ${"project-docs-2"}`, "Writes the bundle's definition under a new id and links it here.", false]]) : ""}
    </div>`)}

    ${sec("Runs as you, outside the sandbox", "each has its own tick, off until you tick it; there is no tick for all", html`<div class="imp-run">
      <div class="muted">These are programs Hangar starts as you, with your files and your login. Read each one whole before you tick it.</div>
      ${imp("Event source", html`Polls for new issues every 15 minutes. <b class="bad">Needed:</b> without it nothing starts this automation, so it cannot be left out.`, { on: on("ev", runs), need: true })}
      <div class="imp-row${on("ev", runs) ? "" : " off"}" style="margin-top:-4px;border-top:0">${code("python3 bin/list-issues.py --repo example/lumen --since last", { lang: "text", copy: false })}</div>
      ${imp("Health check", html`<b class="warn">Runs as soon as it is imported, and at every health check.</b> If you leave it unticked it is left out.`, { on: on("hc", false) })}
      ${code("gh auth status --hostname github.com", { lang: "text", copy: false })}
      ${imp("Hangar-run tool", html`${mono("issue-json")} · uses the environment variables ${mono("GH_HOST")} and ${mono("GH_REPO")} (names only)`, { on: on("tool", false) })}
      ${code("jq '{number, title, labels: [.labels[].name]}'", { lang: "text", copy: false })}
      ${imp("Command action", html`${mono("github-comment")} runs when you approve a draft`, { on: on("cmd", false) })}
      ${code("gh issue comment {target} --body {body}", { lang: "text", copy: false })}
      ${imp("A program it ships", html`${mono("bin/list-issues.py")} · 1.2 KB · marked executable`, { on: on("file", runs) })}
      ${fold("Read bin/list-issues.py", o.everyFile ? "312 lines, shown whole" : "40 lines", html`<div class="pad">${code("#!/usr/bin/env python3\nimport json, subprocess, sys\n# lists issues newer than the last one it saw\nrepo = sys.argv[sys.argv.index('--repo') + 1]\nout = subprocess.run(['gh', 'issue', 'list', '--repo', repo, '--json', 'number,title'], capture_output=True, text=True)\nprint(out.stdout)", { lang: "text", copy: false })}</div>`)}
    </div>`)}

    ${sec("Needs from this home", "Hangar never creates these", html`<div class="stack tight">
      ${o.noConn ? html`<div class="imp-row">${checkRing("fail")}<div class="imp-what"><b>Connector ${mono("github")} is not set up here</b><div class="sub2">The grant above is still offered. The automation arrives with a problem until you add the connector in Connectors.</div></div></div>` : html`<div class="imp-row">${checkRing("pass")}<div class="imp-what"><b>Connector ${mono("github")}</b><div class="sub2">set up here</div></div></div>`}
      <div class="imp-row">${checkRing("warn")}<div class="imp-what"><b>Profile key ${mono("email")} is missing</b><div class="sub2">The instructions use {{profile.email}}. Add it in Settings before it runs.</div></div></div>
      ${o.reads ? html`<div class="imp-row">${checkRing("pass")}<div class="imp-what"><b>Reads your profile: ${mono("name")}, ${mono("team")}</b><div class="sub2">set up here; their values are put into its instructions and stay on this machine</div></div></div>` : ""}
      <div class="imp-row">${checkRing("warn")}<div class="imp-what"><b>It asks for Codex, which is not ready here</b><div class="sub2">${check("Run it on my default, Claude Code, instead", true)}<span class="muted"> Refused if it would drop the budget cap of $0.50 a run.</span></div></div></div>
      <div class="imp-row">${checkRing("pass")}<div class="imp-what"><b>Claude Code</b><div class="sub2">ready: its one agent action, ${mono("github-comment")}, is sent through it</div></div></div>
    </div>`)}

    ${sec("Instructions it brings", "shown whole; they steer drafts, never what it may do", html`<div class="stack tight">
      ${o.reads ? fold("Decision table", "2 rows, told to its runs as rules; shown whole", html`<div class="pad">${code('decision_table:\n  - about: [security]\n    outcome: tell\n    words: "Point to the private security address."\n  - about: [release]\n    action: github-comment\n    outcome: hold\n    words: "Release comments wait for me."', { lang: "yaml", copy: false })}</div>`) : ""}
      ${o.reads ? html`<div class="imp-row">${checkRing("info")}<div class="imp-what"><b>Draft check is on</b><div class="sub2">one more AI call per run with drafts, on your default AI tool; it only holds drafts for you</div></div></div>` : ""}
      ${fold("Steps", "3 steps", html`<div class="pad md"><ol><li>Read the issue the event names.</li><li>Look up similar issues in Project docs.</li><li>Draft one short comment with ${"github-comment"}.</li></ol></div>`)}
      ${fold("Skill: Triage an issue", html`local · ${mono("skills/triage-issue/")} · 2 files`, html`<div class="pad">${code("---\nname: Triage an issue\ndescription: Decide if an issue is a duplicate, a question or a bug.\n---\n\nRead the issue, then look for the same words in Project docs.", { lang: "text", copy: false })}</div>`)}
      ${clash ? html`${imp(html`Skill ${mono("check-duplicates")} differs from yours`, "The bundle's copy is kept as this automation's own. Your global skill is not touched.", { on: true, disabled: true })}${choice("skill", [["Keep the bundle's copy as this automation's own", "Default. It reads its local copy first; the automation file needs no edit.", true], ["Use yours", "Shows a diff of the two first.", false]])}` : ""}
      ${clash ? html`${imp(html`Guideline ${mono("issue-voice")} differs from yours`, "Same choice as for a skill.", { on: true, disabled: true })}${choice("guide", [["Keep the bundle's copy as this automation's own", "Default.", true], ["Use yours", "", false]])}${diff([["@", "guidelines/issue-voice.md"], ["", "Replies are short."], ["-", "Name the issue number in the first line."], ["+", "Do not name the issue number; the thread shows it."]])}` : fold("Guideline: Issue voice", html`global · same as yours · linked, nothing written`, html`<div class="pad">Replies are short. Name the issue number in the first line.</div>`)}
      ${clash ? html`${imp(html`Action ${mono("github-comment")} differs from yours`, "", { on: true, disabled: true })}${choice("act", [["Use yours", "Default. Your command and contract apply.", true], [`Add it as ${"github-comment-2"}`, "Renames it in the permissions and the instructions.", false]])}${diff([["@", "actions.yaml · github-comment"], ["-", "  command: gh pr comment {target} --body {body}"], ["+", "  command: gh issue comment {target} --body {body}"]])}` : ""}
    </div>`)}

    ${o.everyFile ? sec("Every other file it writes", "plain files a skill can tell the AI tool to read; shown whole, nothing is cut", html`<div class="stack tight">
      ${fold(html`${mono("skills/triage-issue/reference.md")}`, "global skill · 2.1 KB · 48 lines", html`<div class="pad">${code("# How to tell a duplicate\n\nSearch the open issues for the same error text first.\n…", { lang: "text", copy: false })}</div>`)}
      ${fold(html`${mono("skills/triage-issue/labels.json")}`, "global skill · 0.4 KB · 12 lines", html`<div class="pad">${code('{ "bug": "kind/bug", "question": "kind/question" }', { lang: "text", copy: false })}</div>`)}
    </div>`) : ""}

    ${sec("Checked as it would load", "run on the files with nothing written", html`<div class="checks">
      <div class="check-row">${checkRing("pass")}<span class="lab">Loads<small>definition</small></span><span class="det">automation.yaml, 1 skill, 1 guideline, 1 pack, 1 action</span></div>
      <div class="check-row">${checkRing("pass")}<span class="lab">Text<small>check</small></span><span class="det">no hidden characters, no secrets, 9 files, 6.4 KB</span></div>
      <div class="check-row">${checkRing(o.noConn ? "fail" : "pass")}<span class="lab">Connector<small>needs</small></span><span class="det">${o.noConn ? "github is not set up here" : "github is set up here"}</span></div>
      <div class="check-row">${checkRing("warn")}<span class="lab">Profile<small>needs</small></span><span class="det">email is missing</span></div>
    </div>`)}

    ${o.blocked ? html`<div class="imp-sum stop">${ic("alert")}<span><b>Import is off.</b> The event source runs as you, and it cannot be left out: nothing else would start this automation. Tick it, or cancel.</span></div>`
      : html`<div class="imp-sum">${ic("info")}<span><b>${o.stale ? "" : o.sum || "8 of 11 grants allowed"}</b> · 3 left unticked: auto, autopilot and send after were earned on the other home's runs. <b>${o.runs || (o.runsOn === false ? "0 of 5" : "2 of 5")} programs that run as you</b> ticked.</span></div>`}
  </div>`;
}

function reviewDialog(o = {}) {
  // The review is long: the mockup shows it whole (the app's dialog scrolls inside), so the page grows to fit.
  document.querySelector("#view .detail").insertAdjacentHTML("beforeend", `<div style="height:${o.clash ? 3900 : 2800}px"></div>`);
  document.getElementById("main").classList.add("imp-whole");
  dialog(`Import: ${o.clash ? "Issue watch" : "Issue watch"}`, reviewBody(o),
    html`${btn("Cancel", { kind: "quiet" })}${o.blocked ? btn("Import paused", { kind: "primary", icon: "check", disabled: true, title: "The event source runs as you and cannot be left out: tick it first" }) : btn("Import paused", { kind: "primary", icon: "check" })}`, { icon: "download", wide: true });
}

function staleDialog() {
  dialog("Import: Issue watch", html`<div class="stack">
    ${alert("Your home changed after this review, so nothing was written.", html`${mono("actions.yaml")} was edited 2 min ago, outside Hangar. It was ${mono("a3f9…c21e")} in the review and is ${mono("7be0…44d1")} now. A tick is only good for the home it was reviewed against.`, "warn")}
    <div class="muted">Review it again: the ticks you made are kept where they still apply.</div></div>`, html`${btn("Cancel", { kind: "quiet" })}${btn("Review again", { kind: "primary", icon: "refresh" })}`, { icon: "download", wide: true });
}

// ---- after the import ------------------------------------------------------------------------------------------------------

const NEXT = card({ icon: "check", title: "Before you resume it", aside: "what is left to do", body: html`<div class="checks">
  <div class="check-row">${checkRing("pass")}<span class="lab">Loads<small>checked after the write</small></span><span class="det">it loaded; no command was run</span></div>
  <div class="check-row">${checkRing("warn")}<span class="lab">Project docs<small>knowledge</small></span><span class="det">waits for Reindex: not read, not pulled yet</span><span class="fix">${btn("Reindex", { icon: "refresh", cls: "sm" })}</span></div>
  <div class="check-row">${checkRing("warn")}<span class="lab">Profile key email<small>needs</small></span><span class="det">missing: its instructions say {{profile.email}}</span><span class="fix">${lnk("Add it in Settings", "#")}</span></div>
  <div class="check-row">${checkRing("fail")}<span class="lab">Connector github<small>needs</small></span><span class="det">not set up here, so its health check fails</span><span class="fix">${lnk("Open Connectors", "#")}</span></div>
</div>`, note: "Hangar never creates a connector or a profile value. Resume when these pass." });

const UNDO = (state = "ready") => state === "ready"
  ? alert("Imported 28 Dec, 10:21 from issue-watch.hangar.yaml.", html`Undo puts every file back as it was, and removes what the import added, while none was edited since. 11 files, 1 action entry.`, "ok", btn("Undo", { icon: "refresh" }))
  : alert("Not undone: nothing was changed.", html`${mono("automations/issue-watch/automation.yaml")} was edited since the import. Hangar puts back exact files only. Undo is offered again when that file is as the import left it.`, "bad");

// ---- states ---------------------------------------------------------------------------------------------------------------

view("export", {
  label: "Export and import", icon: "download", nav: "automations", summary: "One automation as a YAML bundle: export it, review it, import it into another home (#89).",
  states: {
    "export-dialog": { label: "Export…: what goes in, what is named only, what never goes in", sel: true, narrow: true, covers: ["POST /automations/:id/export", "allow-list of files", "evals opt-in", "counts and size"], render: A(() => exportDialog()) },
    "export-done": { label: "Exported: the path and Download", sel: true, narrow: true, covers: ["path, text, warnings", "needs and machine paths"], render: A(exportDone) },
    "export-secret": { label: "Refused: a secret-like value (file, line and rule, never the value)", sel: true, narrow: true, covers: ["credential_in_link, token shapes, authorization headers, key blocks", "nothing written"], render: A(() => exportRefused("secret")) },
    "export-symlink": { label: "Refused: a symbolic link in the folder", sel: true, narrow: true, covers: ["symlink_metadata, regular files only"], render: A(() => exportRefused("symlink")) },
    "export-binary": { label: "Refused: a file that is not text", sel: true, narrow: true, covers: ["UTF-8 only"], render: A(() => exportRefused("binary")) },
    "export-size": { label: "Refused: over 1 MiB or 256 files", sel: true, narrow: true, covers: ["MAX_DEFINITION_BYTES", "256 files"], render: A(() => exportRefused("size")) },
    "export-load": { label: "Refused: the automation does not load", sel: true, narrow: true, covers: ["export runs the same checker as import"], render: A(() => exportRefused("load")) },
    "export-home-path": { label: "Warning: an absolute path under your user folder", sel: true, narrow: true, covers: ["kept as written", "listed under machine paths"], render: A(() => exportDialog({ home: true })) },
    drop: { label: "A file dragged over the list: nothing is imported until you accept", covers: ["drop onto Automations", "FileReader, POST as text"], render: A(dropOverlay, { none: true }) },
    reading: { label: "Reading the file", sel: true, narrow: true, covers: ["POST /automations/import/preview", "size checked first"], render: A(reading) },
    "refused-not-bundle": { label: "Refused: not a bundle", narrow: true, covers: ["no hangar_bundle line"], render: A(() => refused("not-bundle"), { none: true }) },
    "refused-newer": { label: "Refused: made by a newer Hangar", narrow: true, covers: ["hangar_bundle other than 1"], render: A(() => refused("newer"), { none: true }) },
    "refused-big": { label: "Refused: too big", narrow: true, covers: ["1 MiB, 256 files, checked before parsing"], render: A(() => refused("big"), { none: true }) },
    "refused-path": { label: "Refused: a name that is not allowed", narrow: true, covers: ["slug ids, validated segments, no .. or dot-files"], render: A(() => refused("path"), { none: true }) },
    "refused-hidden": { label: "Refused: hidden characters", narrow: true, covers: ["bad_char, padding, hidden_in"], render: A(() => refused("hidden"), { none: true }) },
    "refused-load": { label: "Refused: the automation in it does not load", narrow: true, covers: ["deny_unknown_fields", "overlay check"], render: A(() => refused("load"), { none: true }) },
    review: { label: "Review: every grant has its own tick; programs that run as you are red and off", sel: true, tall: true, narrow: true, covers: ["widening plus reach", "unticked grants left out", "earned auto, autopilot, send after unticked", "knowledge waits for Reindex", "needs from this home", "check before anything is written"], render: A(() => reviewDialog()) },
    "review-runs-all": { label: "Review: every program ticked, one by one; the health check says it runs at once", sel: true, tall: true, narrow: true, covers: ["no bulk tick for programs"], render: A(() => reviewDialog({ ticks: { hc: true, tool: true, cmd: true }, runs: "5 of 5" })) },
    "review-missing-connector": { label: "Review: the connector is not set up here", sel: true, tall: true, narrow: true, covers: ["grant still offered", "links to connector:x shows as a problem"], render: A(() => reviewDialog({ noConn: true })) },
    "review-clash": { label: "Review: the id is taken, and a skill, guideline, pack and action differ from yours", sel: true, tall: true, narrow: true, covers: ["new id suggested", "local copy by default", "use yours or add as <id>-2", "nothing overwritten"], render: A(() => reviewDialog({ clash: true })) },
    "review-every-file": { label: "Review: every file the bundle writes is shown whole, a long script too, nothing cut", sel: true, tall: true, narrow: true, covers: ["every non-definition file listed, collapsed, with size", "scripts whole", "hangar import prints them too"], render: A(() => reviewDialog({ everyFile: true })) },
    "review-rules-and-profile": { label: "Review: the decision table and draft check it brings, and the profile keys it reads", sel: true, tall: true, narrow: true, covers: ["decision_table shown whole", "draft_check noted", "needs.profile listed even when set up"], render: A(() => reviewDialog({ reads: true })) },
    "review-blocked": { label: "Review: the event source is unticked, so Import is off and says why", sel: true, tall: true, narrow: true, covers: ["a required program left out disables Import"], render: A(() => reviewDialog({ blocked: true, runsOn: false })) },
    stale: { label: "Stale: your home changed since the review, nothing written", sel: true, narrow: true, covers: ["plan recomputed under the lock", "hash differs"], render: A(staleDialog) },
    imported: { label: "Imported, paused: what is left to do before resuming", sel: true, tall: true, covers: ["paused before any file exists", "pack held for Reindex", "needs", "no command run"], render: A(() => toasts([["Imported Issue watch, paused: 11 files written.", "ok", "Undo"]]), { imported: true, undoCard: UNDO(), cards: NEXT }) },
    "imported-card": { label: "The automation's card: Imported … · Undo", sel: true, covers: ["GET /automations/:id/import/last", "Undo while every file is as left"], render: A(null, { imported: true, undoCard: UNDO() }) },
    "undo-refused": { label: "Undo refused: a file was edited since the import", sel: true, covers: ["exact bytes back, or nothing"], render: A(() => toasts([["Not undone: a file changed since the import.", "bad"]]), { imported: true, undoCard: UNDO("refused") }) },
    undone: { label: "Undone: the home is as it was", sel: true, covers: ["POST /imports/:id/undo"], render: A(() => toasts([["Undone: Issue watch and its 11 files are gone.", "ok"]]), { none: true }) },
  },
});
