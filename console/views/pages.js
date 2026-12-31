// #90: Notion and Confluence, read as a knowledge source and written as a page action.
//
// Rules the states below show:
//  - a Notion source is read by Hangar through the owner's connector, one pinned read a page, only when the owner
//    clicks Reindex and then on the pack's refresh; a tree is served at trust low and re-read in turn;
//  - a page action never writes on its own: a draft names a parent (create) or a page (replace, append), and the
//    contract pins where it may go (`parents`, `pages`, and pages this action created);
//  - a replace is approved from a diff of the page as it is now; if the page changed after the run read it, nothing is
//    written and the draft comes back with the new diff;
//  - Undo is offered for 7 days while the page is as Hangar left it; Confluence create has none through the connector,
//    so `publish: draft` is the safe default and `current` says "no Undo" on the button.
import { view, layout, top, html, head, card, btn, alert, pill, tag, kv, grid, tbl, diff, dhead, lnk, row, meta, runRing, tabs, keys, check, ic, empty, skelRows, toasts } from "../mock.js";
import { KNOWLEDGE } from "../data.js";
import { page as knowledgePage } from "./knowledge.js";
import { page as actionsPage, ACTIONS } from "./actions.js";

const mono = (t) => html`<span class="mono">${t}</span>`;
const sub = (t) => html`<div class="sub2">${t}</div>`;

// ---- Knowledge: a Notion source in the Remote sources card -------------------------------------------------------------

const NOTES = { id: "product-notes", name: "Product notes", trust: "low", sources: 2, fresh: "1h", stale: false, used: ["issue-triage"], tags: ["notes"] };
const WAIT = html`<span class="warn">waiting</span>${sub("waiting for Reindex: Hangar fetches a new or changed remote source only when you start it")}`;

/** The two Notion sources; `k` says what happened to which. */
function notionRows(k) {
  const pageRow = (last) => ["notion", html`<b>Product plan</b>${sub(mono("page 1f2e3d4c-5b6a-4798-9a0b-1c2d3e4f5a6b · via notion"))}`, last];
  const treeRow = (last) => ["notion", html`<b>Team handbook</b> ${tag("trust low")}${sub(mono("page 9a8b7c6d-… and the pages under it · via notion"))}${sub("read in turn: 25 a refresh · a change is seen within 5 refreshes")}`, last];
  const ok1 = html`<span class="ok">unchanged 08:00</span>${sub("read to compare: same text as 2026-12-17 · under $0.01")}`;
  const ok2 = html`<span class="ok">changed 08:00</span>${sub("84 pages, 25 read · skipped: 3 databases · 2 blocks the connector did not return · $0.04")}`;
  switch (k) {
    case "waiting": return [pageRow(WAIT), treeRow(WAIT)];
    case "fetching": return [pageRow(html`<span class="info">fetching…</span>${sub("one short Claude Code session, reading this page")}`), treeRow(ok2)];
    case "changed": return [pageRow(html`<span class="ok">changed 08:00</span>${sub("edited 2026-12-18 · 1 block the connector did not return, shown as a line in the text · $0.01")}`), treeRow(ok2)];
    case "truncated": return [pageRow(html`<span class="bad">not indexed 08:00</span>${sub("Notion cut the page short (it is too long to return whole): not indexed, the last version kept")}`), treeRow(ok2)];
    case "transient": return [pageRow(ok1), treeRow(html`<span class="warn">failed 08:00</span>${sub("Notion was busy (rate limit): nothing changed in the index; tried again at the next refresh")}`)];
    case "lasting": return [pageRow(html`<span class="bad">failed 08:00</span>${sub("the connector answered with a different page than the one asked for: nothing indexed. Tried again in a day.")}`), treeRow(ok2)];
    case "no-tool": return [pageRow(html`<span class="bad">cannot read</span>${sub(html`the connector ${mono("notion")} does not list ${mono("notion-fetch")} at its read level`)}`), treeRow(html`<span class="bad">cannot read</span>${sub("same reason")}`)];
    case "no-claude": return [pageRow(html`<span class="bad">cannot read</span>${sub("Claude Code is not ready here")}`), treeRow(html`<span class="bad">cannot read</span>${sub("Claude Code is not ready here")}`)];
    case "removals": return [pageRow(ok1), treeRow(html`<span class="warn">waiting 08:00</span>${sub("61 of 84 pages are gone from the tree: nothing removed yet; click Reindex to confirm")}${sub(btn("Reindex to confirm", { icon: "refresh", cls: "sm" }))}`)];
    case "over": return [pageRow(ok1), treeRow(html`<span class="warn">changed 08:00</span>${sub("more than 1,000 pages under it: the first 1,000 are indexed, and nothing is removed while the tree is this big · $0.04")}`)];
    case "gone": return [pageRow(html`<span class="bad">removed 08:00</span>${sub("Notion says the page is not found, or it is in the trash: its text is no longer served")}`), treeRow(ok2)];
    default: return [pageRow(ok1), treeRow(ok2)];
  }
}

function knowledge(k) {
  knowledgePage("product-notes", { packs: [...KNOWLEDGE, NOTES], notion: notionRows(k) });
  const slot = document.querySelector("#view .detail .head, #view .detail h1");
  const warn = { "no-tool": ["Notion cannot be read.", html`The connector ${mono("notion")} does not list ${mono("notion-fetch")}. Add it to the connector's read level in Connectors, then Reindex. This also shows in Health.`, "bad"], "no-claude": ["Notion cannot be read.", "Notion is read through Claude Code, and it is not ready here. Fix it in AI tools, then Reindex.", "bad"], waiting: ["A source waits for you.", "Hangar fetches a new or changed remote source only when you start it. Press Reindex; nothing has failed.", "info"], removals: ["Pages are waiting to be removed.", "Hangar will not remove most of a tree on its own: a Notion outage can look like this. Reindex confirms it.", "warn"] }[k];
  if (warn) document.querySelector("#view .detail .card")?.insertAdjacentHTML("beforebegin", String(alert(...warn)));
}

// ---- Actions: a page action ----------------------------------------------------------------------------------------------

const NOTION_ACTION = { id: "weekly-notes", name: "Weekly notes in Notion", desc: "Keeps each week's notes as a page under Team notes.", kind: html`Page · Notion`, delivery: "Claude Code writes the page through the notion connector; 60 s to undo", pol: { "pr-digest": "approve" }, contract: ["parents: Team notes", "pages: Product plan", "own pages", "at most 20,000 characters", "links only to github.com"] };
const CONF_ACTION = { id: "wiki-release-page", name: "Release page in Confluence", desc: "Puts the release page under Release pages in the ENG space.", kind: html`Page · Confluence`, delivery: "Claude Code writes the page through the atlassian connector; 60 s to undo", pol: { "pr-digest": "approve" }, contract: ["parents: Release pages", "own pages"] };

const toolRow = (name, ok, note = "") => [mono(name), ok ? html`<span class="ok">found</span>` : html`<span class="bad">missing</span>`, note];

function pageActionCard(o = {}) {
  const conf = o.provider === "confluence";
  const tools = conf
    ? [toolRow("getConfluencePage", true, "reads the page first"), toolRow("createConfluencePage", !o.noTool, "creates it"), toolRow("updateConfluencePage", true, "replace, append, and Undo of those")]
    : [toolRow("notion-fetch", true, "reads the page first"), toolRow("notion-create-pages", !o.noTool, "creates it"), toolRow("notion-update-page", true, "replace and append"), toolRow("notion-delete-pages", true, "Undo of a create"), toolRow("notion-restore-version", true, "Undo of a replace or append")];
  const made = conf
    ? [[lnk("Release 3.2", "#"), "27 Dec", html`<span class="muted">draft: not published yet</span>`], [lnk("Release 3.1", "#"), "20 Dec", html`<span class="warn">no Undo: delete it in Confluence</span>`]]
    : [[lnk("Weekly notes: 21 Dec", "#"), "21 Dec", html`<span class="warn">Undo until 28 Dec</span>`], [lnk("Weekly notes: 14 Dec", "#"), "14 Dec", html`<span class="muted">Undo ended after 7 days</span>`]];
  return html`
    ${o.noParents ? alert("This action does not load.", html`${mono(conf ? "wiki-release-page" : "weekly-notes")} creates pages but names no ${mono("parents")}: nothing pins where a page goes. Add the pages it may be created under.`, "bad") : ""}
    ${o.toOnPage ? alert("This action does not load.", html`${mono("to")} is set on ${mono("weekly-notes")}, which is a page action. A page goes to a parent or a page, never to people. Remove ${mono("to")}.`, "bad") : ""}
    ${o.noTool ? alert("A tool is missing.", html`The connector does not list ${mono(conf ? "createConfluencePage" : "notion-create-pages")} at its write level, so this action cannot create pages. Undo needs its own tools; it says so on the draft when one is missing.`, "bad") : ""}
    ${o.wide ? alert("pr-digest can write pages without a draft.", html`Its ${mono("notion")} connector is granted a level that includes ${mono("notion-create-pages")} and ${mono("notion-update-page")}. A run could write a page itself, with no draft to approve. Grant it the read level only, and let this action write.`, "warn", btn("Open the automation", { cls: "sm" })) : ""}
    ${card({ icon: "send", title: conf ? "Release page in Confluence" : "Weekly notes in Notion", aside: "a page action", body: html`
      ${grid(3, conf
        ? [kv("Where", "example.atlassian.net", "space ENG (131073)"), kv("Publish", o.publish === "current" ? "current" : "draft", o.publish === "current" ? "Publish: no Undo through the connector" : "Create draft in Confluence: the owner publishes"), kv("Pages it may touch", "under Release pages, and its own", "direct children only")]
        : [kv("Where", "the notion connector", "one workspace"), kv("Pages it may touch", "under Team notes, Product plan, and its own", "direct children only"), kv("Size", "at most 20,000 characters", "links only to github.com")])}
      ${tbl(["Tool", "Found", "Used for"], tools)}`, note: "Hangar looks the tools up by their names in the connector's levels. A draft is checked against the contract when it is proposed, when you send it, and again before the call." })}
    ${card({ icon: "layers", title: "Pages this action created", aside: "kept by Hangar, never taken from a run's text", body: tbl(["Page", "Created", "Undo"], made) })}`;
}

function actions(opts = {}) {
  const act = opts.provider === "confluence" ? CONF_ACTION : NOTION_ACTION;
  actionsPage([...ACTIONS, act], "", false, pageActionCard(opts));
}

// ---- Inbox: a page draft ----------------------------------------------------------------------------------------------------

const BODY_NEW = "## Week of 28 December\n\n- Merged the retry change (#412) and the docs for it.\n- Two open questions on the queue rename; both are in the thread.\n- Next: the 3.3 deprecation list.";
const PARENT = "Team notes";

/** The line diff of a replace, unchanged sections folded. */
const REPLACE = [["@", "Release plan"], ["", "… 2 sections unchanged (14 lines)"], ["@", "## Open questions"], ["", "- Should the queue rename ship in 3.3?"], ["-", "- Who owns the migration guide? (open)"], ["+", "- Who owns the migration guide? Sam, by 6 Jan."], ["+", "- Does the 3.3 deprecation list need a vote?"], ["@", "## Risks"], ["", "… 1 section unchanged (6 lines)"]];
const BASE_PAGE = ["# Release plan", "", "## Scope", "The retry change, the docs for it, and the queue rename.", "", "## Open questions", "- Should the queue rename ship in 3.3?", "- Who owns the migration guide? (open)", "", "## Risks", "The rename touches every config file."];
const WHOLE = ["# Release plan", "", "## Scope", "The retry change, the docs for it, and the queue rename.", "", "## Open questions", "- Should the queue rename ship in 3.3?", "- Who owns the migration guide? Sam, by 6 Jan.", "- Does the 3.3 deprecation list need a vote?", "", "## Risks", "The rename touches every config file."];

function bodyCard(o) {
  const mode = o.mode;
  const conf = o.provider === "confluence";
  if (mode === "create") {
    return card({ title: "New page", right: html`${btn("Raw", { cls: "sm" })}${btn("Copy", { icon: "copy", cls: "sm" })}`, body: html`<div class="pad stack"><div class="kv"><small>Title</small><b>Weekly notes: 28 Dec</b></div><div class="draft-text md"><h2>Week of 28 December</h2><ul><li>Merged the retry change (#412) and the docs for it.</li><li>Two open questions on the queue rename; both are in the thread.</li><li>Next: the 3.3 deprecation list.</li></ul></div></div>`, note: "Shown as it will be written: Hangar escapes every tag, so nothing notifies anyone, and images are refused." });
  }
  const tab = o.tab || "changes";
  const append = mode === "append";
  const lines = append ? [["@", "end of the page"], ["", "… the last 5 lines of the page as it is now"], ["", "The rename touches every config file."], ["+", ""], ["+", "## Week of 28 December"], ["+", "- Merged the retry change (#412)."], ["+", "- Next: the 3.3 deprecation list."]] : REPLACE;
  const content = tab === "now" ? diff(BASE_PAGE.map((l) => ["", l])) : tab === "whole" ? diff((append ? [...BASE_PAGE, "", "## Week of 28 December", "- Merged the retry change (#412).", "- Next: the 3.3 deprecation list."] : WHOLE).map((l) => ["", l])) : diff(o.changed ? [["@", "Release plan"], ["", "… 2 sections unchanged (14 lines)"], ["@", "## Open questions"], ["-", "- Who owns the migration guide? Sam, by 5 Jan."], ["+", "- Who owns the migration guide? Sam, by 6 Jan."], ["+", "- Does the 3.3 deprecation list need a vote?"], ["", "… 1 section unchanged (6 lines)"]] : lines);
  return card({ title: append ? "Added to the end" : "Changes to the page", aside: append ? "+3 lines" : o.changed ? "+2 −1 lines, 1 section" : "+2 −1 lines, 1 section of 3", right: html`<span class="muted">read at ${o.readAt || "14:05"}</span>`,
    body: html`${tabs([["Changes", null, "changes"], ["Whole new page", null, "whole"], ["Page as it is now", null, "now"]], tab, "", {})}<div class="pad">${content}</div>${tab === "changes" && !append ? html`<div class="pad muted">Unchanged sections are folded. Text someone else added since the last run is marked.</div>` : ""}`,
    note: conf && !append ? "Replaced as a new version: Confluence keeps every earlier version." : "Both versions are Hangar's own plain-Markdown reading of the page, so the diff is exact." });
}

function contractRows(o) {
  const conf = o.provider === "confluence";
  const rows = o.mode === "create"
    ? [[o.refusedParent ? "fail" : "pass", conf ? "parent: Release pages (ENG)" : "parent: Team notes", o.refusedParent ? "“Archive” is not one of the parents this action may use" : "a direct child of a parent it may use"], ["pass", "at most 20,000 characters", "612 now"], ["pass", "links only to github.com", "passes"]]
    : [[o.refusedPage ? "fail" : "pass", "page: Release plan", o.refusedPage ? "“Old plan” is not in pages, and this action did not create it" : "named in pages"], ["pass", "at most 20,000 characters", "1,940 now"], ["pass", "links only to github.com", "passes"]];
  return html`<div class="checks rules">${rows.map(([s, l, d]) => html`<div class="check-row"><span class="ring ${s === "pass" ? "ok" : "bad"}"></span><span class="lab">${l}</span><span class="det">${d}</span></div>`)}</div>`;
}

function whereCard(o) {
  const conf = o.provider === "confluence";
  const create = o.mode === "create";
  const target = create ? (conf ? "a new page under Release pages" : "a new page under Team notes") : o.mode === "append" ? "the end of “Release plan”" : "“Release plan”, replaced";
  const prov = conf ? "Confluence · example.atlassian.net · space ENG" : "Notion";
  const conf2 = conf;
  const check1 = o.checking ? html`<span class="muted">Checking ${create ? "the parent" : "the page"}…</span>` : o.unread ? html`<span class="warn">Could not read ${create ? "the parent" : "the page"}</span>` : o.mode === "create" ? html`under “${conf ? "Release pages" : PARENT}” · ${lnk("Open", "#")}` : html`${lnk("Open “Release plan”", "#")}`;
  return card({ icon: "send", title: "Where it goes", body: grid(3, [
    kv("Page", target, prov),
    kv(create ? "Parent" : "Page now", check1, o.checking ? "Hangar reads it before you can send: nothing is written yet" : o.unread ? (create ? "not checked, so an auto write would wait for you" : "no diff to approve, so Send is off") : create ? "read by Hangar itself, never from the run's word" : `read at ${o.readAt || "14:05"} · 1,940 characters`),
    kv(conf && create ? "Publish" : "Undo", conf && create ? (o.publish === "current" ? html`<span class="warn">current: published at once</span>` : "draft: you publish it") : "7 days, while the page is as Hangar left it", conf && create && o.publish === "current" ? "no Undo through the connector: delete it in Confluence" : "after the 60 s window")]),
    note: o.mode === "create" ? "Send waits 60 s so you can undo. After the write Hangar reads the page back and says if it differs from what you approved." : "Send waits 60 s. After it, Hangar reads the page again: if it changed since the diff, nothing is written and the draft comes back here." });
}

function statusBlocks(o) {
  const conf = o.provider === "confluence";
  const s = o.state;
  const out = [];
  if (o.unread && o.mode !== "create") out.push(alert("The page could not be read.", "Hangar will not ask you to approve a change it cannot show you. Send is off. Try again, or reject the draft.", "warn", btn("Check again", { cls: "sm", icon: "refresh" })));
  if (o.unread && o.mode === "create") out.push(alert("The parent could not be read, so it was not checked.", "You can still send it: the contract is checked again right before the write. An automatic send would wait for you instead.", "warn", btn("Check again", { cls: "sm", icon: "refresh" })));
  if (o.changed) out.push(alert("The page changed since the run read it.", html`Someone edited “Release plan” at 14:31. Nothing was written, and your earlier approval no longer counts. This is the new diff: look at it, then send again.`, "warn"));
  if (o.refusedParent || o.refusedPage) out.push(alert("Refused by the action's contract.", o.refusedParent ? html`The run named the parent “Archive”, which ${mono("weekly-notes")} may not use. It never waited for you. Nothing was written. If the rule is wrong, change the contract.` : html`The run named “Old plan”. A replace may only touch pages in ${mono("pages")} or pages this action created. Nothing was written.`, "bad"));
  if (s === "sending") out.push(alert("Sending in 42 s.", html`Undo puts it back here, unchanged. Send now skips the wait. After that Claude Code ${o.mode === "create" ? "creates" : "writes"} the page through ${conf ? "Atlassian" : "Notion"}, with one planned call.`, "info"));
  if (s === "children") out.push(alert("Nothing written: it would delete child pages.", html`Replacing “Release plan” would remove 2 pages under it. Hangar never allows that. Ask the automation to append, or edit the page yourself.`, "bad"));
  if (s === "failed") out.push(alert("The write failed, and nothing was written.", html`${conf ? "Atlassian" : "Notion"} answered “page not found”. Hangar read the page again to be sure: it is as it was. You can try again from the Inbox.`, "bad"));
  if (s === "unsure") out.push(alert("The write may or may not have happened.", html`${conf ? "Atlassian" : "Notion"} gave no answer Hangar could use. It will not retry, so a page is never made twice. ${lnk("Open the page", "#")} to see, then say so below.`, "bad", html`${btn("It is there", { cls: "sm", icon: "check" })}${btn("It is not there", { cls: "sm", icon: "x" })}`));
  if (s === "sent") out.push(alert(`Sent through ${conf ? "Atlassian" : "Notion"}.`, html`${o.mode === "create" ? "Created" : "Written"} at 14:42 and read back: it matches what you approved. ${lnk("Open page", "#")}`, "ok"));
  if (s === "readback") out.push(alert(`Sent, but ${conf ? "Confluence" : "Notion"} changed the text.`, html`Hangar read the page back and it is not exactly what you approved: ${conf ? "Confluence" : "Notion"} turned 1 link into a short link.<div class="mono" style="margin-top:6px">− https://github.com/example/lumen/pull/412<br>+ https://github.com/example/lumen/pull/412?src=notion</div>A recommended action item asks whether to correct it. ${lnk("Open page", "#")}`, "warn"));
  if (s === "undo") out.push(alert("Undo is available until 4 Jan.", html`The page is as Hangar left it, so Undo can ${o.mode === "create" ? "move it to the Trash, where it can be restored" : "put back the version from just before the write"}.`, "info", btn("Undo", { icon: "refresh", cls: "sm" })));
  if (s === "undone") out.push(alert("Undone.", o.mode === "create" ? "The page is in Notion's Trash. Restore it there if you change your mind." : "The page is back as it was before the write; Hangar read it to check.", "ok"));
  if (s === "undo-gone") out.push(alert("Undo is not available.", o.mode === "create" ? "The page was edited after Hangar wrote it, so Hangar will not remove it. Delete it in Notion if you want it gone." : "Someone edited the page after Hangar wrote it. Undoing would also undo their change, so it is not offered. Use the page's history in Notion.", "warn"));
  if (s === "undo-cut-off") out.push(alert("Undo was cut off; it is offered again.", "Hangar stopped before it asked Notion for anything, so the page is as Hangar left it. Undo again when you are ready.", "info", btn("Undo", { icon: "refresh", cls: "sm" })));
  if (s === "undo-unconfirmed") out.push(alert("Hangar could not confirm the Undo.", html`It asked Notion to ${o.mode === "create" ? "move the page to the Trash" : "put back the version from before the write"}, but could not read the page afterwards to check. Look at the page in Notion, then say what you see: Hangar never asks twice on its own.`, "warn", html`${btn("It is undone", { cls: "sm", icon: "check" })}${btn("It is not undone", { cls: "sm" })}`));
  if (s === "no-undo") out.push(alert("No Undo for this one.", "Confluence's connector has no way to delete a page. It was published. Delete it in Confluence if it should go, or set publish: draft for next time.", "warn"));
  return out;
}

function buttons(o) {
  const conf = o.provider === "confluence";
  const create = o.mode === "create";
  const reject = btn("Reject", { icon: "x", kbd: "r" });
  const pending = !o.state || o.state === "pending";
  if (!pending) return o.state === "sending" ? html`${btn("Undo", { icon: "x", kbd: "u" })}${btn("Send now", { kind: "primary", icon: "send", kbd: "n" })}` : "";
  if (o.checking) return html`${reject}${btn("Checking…", { kind: "primary", icon: "send", disabled: true })}`;
  if (o.unread && !create) return html`${reject}${btn("Send", { kind: "primary", icon: "send", disabled: true, title: "The page could not be read, so there is no diff to approve" })}`;
  const label = create ? (conf ? (o.publish === "current" ? "Publish" : "Create draft in Confluence") : "Create page") : o.mode === "append" ? "Add to page" : "Replace page";
  return html`${reject}${btn(label, { kind: "primary", icon: create && conf && o.publish !== "current" ? "edit" : "send", kbd: "a" })}`;
}

function draftDetail(o) {
  const conf = o.provider === "confluence";
  const title = o.mode === "create" ? "Weekly notes: 28 Dec" : o.mode === "append" ? "Add this week to Release plan" : "Update Release plan";
  const st = o.state || "pending";
  const tone = { pending: "warn", sending: "info", sent: "ok", readback: "ok", undo: "ok", undone: "", "undo-gone": "ok", "no-undo": "ok", "undo-cut-off": "ok", "undo-unconfirmed": "warn", failed: "bad", unsure: "bad", children: "bad" }[st];
  const pillText = o.refusedParent || o.refusedPage ? "refused" : st === "undo" || st === "undo-gone" || st === "no-undo" || st === "readback" || st === "undo-cut-off" || st === "undo-unconfirmed" ? "sent" : st === "children" || st === "failed" || st === "unsure" ? "failed" : st;
  const kind = `${o.mode === "create" ? "new page" : o.mode === "append" ? "added to a page" : "replaces a page"} in ${conf ? "Confluence" : "Notion"}`;
  return html`
    ${dhead(html`${pill(pillText, o.refusedParent || o.refusedPage ? "bad" : tone)}<span class="muted">${conf ? "Release page in Confluence" : "Weekly notes in Notion"} · ${kind}</span>`, buttons(o), { href: "#", label: "Inbox" })}
    ${head(title, [lnk("Weekly PR digest · 28 Dec", "#"), lnk("pr-digest", "#"), html`proposed 9m ago`, ...(o.mode === "create" ? [html`<b>a new page under ${o.provider === "confluence" ? "Release pages" : PARENT}</b>`] : [html`<b>${o.mode === "append" ? "adds to" : "replaces"} “Release plan”</b>`])])}
    ${statusBlocks(o).map((b) => b)}
    ${bodyCard(o)}
    ${whereCard(o)}
    ${card({ icon: "shield", title: "Contract", aside: o.refusedParent || o.refusedPage ? html`<span class="bad">1 of 3 broken</span>` : html`<span class="muted">all 3 rules pass</span>`, body: contractRows(o), note: html`Checked by Hangar from <span class="mono">actions.yaml</span> when the draft was proposed, when you send it, and on the call itself; the agent cannot change it.` })}
    ${card({ title: "Decision", body: grid(3, [kv("Policy", "approve", o.mode === "create" ? "" : "replace and append always wait for you, and never go in a batch or from a chat"), kv("Decided", st === "pending" ? "—" : "9m ago", st === "pending" ? "" : "from the Inbox"), kv("Outcome", st === "sent" ? "written and read back" : st === "pending" ? "—" : st)]) })}`;
}

function draftPage(o) {
  const title = o.mode === "create" ? "Weekly notes: 28 Dec" : o.mode === "append" ? "Add this week to Release plan" : "Update Release plan";
  const waiting = !o.state || ["pending", "sending"].includes(o.state);
  top(["Work", "Inbox", title]);
  const { list: L, detail: D } = layout("split", { sel: true });
  const r = row(runRing(waiting ? "queued" : o.refusedParent || o.refusedPage || ["failed", "unsure", "children"].includes(o.state) ? "failed" : "succeeded"), html`<a href="#">${title}</a>`, "9m", meta([o.provider === "confluence" ? "Release page in Confluence" : "Weekly notes in Notion", o.mode === "create" ? "new page" : o.mode, waiting ? "" : o.refusedParent || o.refusedPage ? "refused" : o.state === "children" || o.state === "failed" ? "failed · nothing written" : "sent"]), { on: true, id: "pd1" });
  L(html`<div class="list-top">${tabs([["Waiting for me", null, "pending"], ["Decided", null, "decided"]], waiting ? "pending" : "decided", "", { hrefFor: () => "#" })}</div><div class="rows">${r}</div>${keys([["j k", "move"], ["a", "approve"], ["r", "reject"]])}`);
  D(draftDetail(o));
}

const D = (o) => () => draftPage(o);
const N = { provider: "notion" };
const C = { provider: "confluence" };

const NAVS = { "actions-": "actions", "draft-": "inbox" };
const withNav = (states) => Object.fromEntries(Object.entries(states).map(([k, st]) => { const p = Object.keys(NAVS).find((x) => k.startsWith(x)); return [k, p ? { ...st, nav: NAVS[p] } : st]; }));

view("pages", {
  label: "Notion and Confluence", icon: "book", nav: "knowledge", summary: "Notion as a source Hangar reads, and a page action that writes pages through a connector (#90).",
  states: withNav({
    "know-waiting": { label: "Knowledge: a new Notion source waits for Reindex", sel: true, tall: true, covers: ["knowledge_state.waiting", "the owner starts every remote source"], render: () => knowledge("waiting") },
    "know-fetching": { label: "Knowledge: fetching one page", sel: true, tall: true, covers: ["one pinned session a page"], render: () => knowledge("fetching") },
    "know-indexed": { label: "Knowledge: a page and a tree, unchanged and changed", sel: true, tall: true, covers: ["page count", "read in turn: 25 a refresh", "skipped by kind: databases, unknown blocks", "cost", "trust low for a tree"], render: () => knowledge("ok") },
    "know-changed": { label: "Knowledge: a page changed, with a block the connector did not return", sel: true, tall: true, covers: ["unknown blocks shown as a line and counted"], render: () => knowledge("changed") },
    "know-truncated": { label: "Knowledge: Notion cut a page short, so it is not indexed", sel: true, tall: true, covers: ["a truncated page fails for good", "the last version kept"], render: () => knowledge("truncated") },
    "know-transient": { label: "Knowledge: Notion was busy; the index is kept and tried again", sel: true, tall: true, covers: ["ReadError::Transient", "outages never remove pages"], render: () => knowledge("transient") },
    "know-lasting": { label: "Knowledge: a lasting failure; tried again in a day", sel: true, tall: true, covers: ["ReadError::Fixed", "wrong page answered"], render: () => knowledge("lasting") },
    "know-no-tool": { label: "Knowledge: the connector does not list notion-fetch", sel: true, tall: true, covers: ["registry check: missing tool"], render: () => knowledge("no-tool") },
    "know-no-claude": { label: "Knowledge: Claude Code is not ready", sel: true, tall: true, covers: ["agent_ready(Claude)"], render: () => knowledge("no-claude") },
    "know-removals": { label: "Knowledge: most of a tree is gone; nothing removed until Reindex", sel: true, tall: true, covers: ["more than half or all waits for the owner"], render: () => knowledge("removals") },
    "know-over": { label: "Knowledge: a tree past 1,000 pages; removals paused", sel: true, tall: true, covers: ["1,000 pages, depth 10", "the listing is incomplete"], render: () => knowledge("over") },
    "know-gone": { label: "Knowledge: a page that is gone or in the trash is removed", sel: true, tall: true, covers: ["exact not-found, or trash"], render: () => knowledge("gone") },
    "actions-page": { label: "Actions: a Notion page action, its tools, and the pages it created", sel: true, tall: true, covers: ["kind Page · Notion", "contract chips: parents, pages, own pages", "tools found", "Undo availability"], render: () => actions({ provider: "notion" }) },
    "actions-confluence": { label: "Actions: a Confluence page action, publish: draft", sel: true, tall: true, covers: ["site and space", "publish: draft | current", "no Undo for current"], render: () => actions({ provider: "confluence", publish: "draft" }) },
    "actions-confluence-current": { label: "Actions: Confluence with publish: current; the button says no Undo", sel: true, tall: true, covers: ["publish: current"], render: () => actions({ provider: "confluence", publish: "current" }) },
    "actions-no-parents": { label: "Actions: a create action with no parents does not load", sel: true, tall: true, covers: ["nothing pins where a page goes"], render: () => actions({ provider: "notion", noParents: true }) },
    "actions-no-tool": { label: "Actions: a create tool is missing from the connector", sel: true, tall: true, covers: ["a load problem; undo tool missing says Undo is off"], render: () => actions({ provider: "notion", noTool: true }) },
    "actions-to": { label: "Actions: to on a page action does not load", sel: true, tall: true, covers: ["to and targets refused on a page action"], render: () => actions({ provider: "notion", toOnPage: true }) },
    "actions-wide-grant": { label: "Actions: an automation's connector level could write a page with no draft", sel: true, tall: true, covers: ["health warning on a granted write level"], render: () => actions({ provider: "notion", wide: true }) },
    "draft-create-checking": { label: "Draft, new page: checking the parent", sel: true, covers: ["pinned read of the parent"], render: D({ ...N, mode: "create", checking: true }) },
    "draft-create-unread": { label: "Draft, new page: the parent could not be read, so it was not checked", sel: true, tall: true, covers: ["an auto write would wait"], render: D({ ...N, mode: "create", unread: true }) },
    "draft-create": { label: "Draft, new page in Notion: Create page", sel: true, tall: true, covers: ["rendered body with a raw toggle", "contract ticks", "60 s countdown"], render: D({ ...N, mode: "create" }) },
    "draft-create-sending": { label: "Draft, new page: sending in 42 s, with Undo", sel: true, tall: true, covers: ["undo_secs"], render: D({ ...N, mode: "create", state: "sending" }) },
    "draft-create-refused": { label: "Draft, new page: refused, the parent is not allowed (under Decided)", sel: true, tall: true, covers: ["contract parents"], render: D({ ...N, mode: "create", refusedParent: true, state: "refused" }) },
    "draft-create-confluence-draft": { label: "Draft, new page in Confluence: Create draft in Confluence", sel: true, tall: true, covers: ["publish: draft"], render: D({ ...C, mode: "create", publish: "draft" }) },
    "draft-create-confluence-current": { label: "Draft, new page in Confluence: Publish, no Undo", sel: true, tall: true, covers: ["publish: current", "no Undo"], render: D({ ...C, mode: "create", publish: "current" }) },
    "draft-create-sent": { label: "Draft, new page: sent, Open page, read back", sel: true, tall: true, covers: ["written.url", "read-back matches"], render: D({ ...N, mode: "create", state: "sent" }) },
    "draft-create-undo": { label: "Draft, new page: Undo available for 7 days", sel: true, tall: true, covers: ["notion-delete-pages"], render: D({ ...N, mode: "create", state: "undo" }) },
    "draft-create-undo-cut-off": { label: "Draft, new page: an Undo cut off before it asked Notion is offered again", sel: true, tall: true, covers: ["page_writes.undo claimed without calling: released at start"], render: D({ ...N, mode: "create", state: "undo-cut-off" }) },
    "draft-create-undo-unconfirmed": { label: "Draft, new page: an Undo Hangar could not confirm asks what you see", sel: true, tall: true, covers: ["undo calling, read-back failed", "POST /pages/:id/undo/confirm {done}"], render: D({ ...N, mode: "create", state: "undo-unconfirmed" }) },
    "draft-create-undone": { label: "Draft, new page: undone, in the Trash", sel: true, tall: true, covers: ["page_writes.undone_at"], render: D({ ...N, mode: "create", state: "undone" }) },
    "draft-create-undo-gone": { label: "Draft, new page: Undo not available, edited since", sel: true, tall: true, covers: ["after_hash differs"], render: D({ ...N, mode: "create", state: "undo-gone" }) },
    "draft-create-no-undo": { label: "Draft, new page in Confluence: published, no Undo", sel: true, tall: true, covers: ["the connector has no delete tool"], render: D({ ...C, mode: "create", publish: "current", state: "no-undo" }) },
    "draft-replace": { label: "Draft, replace: the diff, with the whole page and the page as it is now one click away", sel: true, tall: true, covers: ["page_diff", "sections folded", "read at"], render: D({ ...N, mode: "replace" }) },
    "draft-replace-whole": { label: "Draft, replace: the Whole new page tab", sel: true, tall: true, covers: ["tabs"], render: D({ ...N, mode: "replace", tab: "whole" }) },
    "draft-replace-now": { label: "Draft, replace: the Page as it is now tab", sel: true, tall: true, covers: ["tabs"], render: D({ ...N, mode: "replace", tab: "now" }) },
    "draft-replace-checking": { label: "Draft, replace: checking the page", sel: true, covers: ["pinned read at ingest"], render: D({ ...N, mode: "replace", checking: true }) },
    "draft-replace-unread": { label: "Draft, replace: the page could not be read, Send is off", sel: true, tall: true, covers: ["no diff to approve"], render: D({ ...N, mode: "replace", unread: true }) },
    "draft-replace-changed": { label: "Draft, replace: the page changed since the run read it; new diff, approval reset", sel: true, tall: true, covers: ["sending → pending, compare-and-set"], render: D({ ...N, mode: "replace", changed: true, readAt: "14:32" }) },
    "draft-replace-refused": { label: "Draft, replace: refused, the page is not in pages", sel: true, tall: true, covers: ["contract pages"], render: D({ ...N, mode: "replace", refusedPage: true, state: "refused" }) },
    "draft-replace-children": { label: "Draft, replace: would delete child pages, nothing written", sel: true, tall: true, covers: ["allow_deleting_content never set"], render: D({ ...N, mode: "replace", state: "children" }) },
    "draft-replace-failed": { label: "Draft, replace: failed, nothing written", sel: true, tall: true, covers: ["failed, never marked sent"], render: D({ ...N, mode: "replace", state: "failed" }) },
    "draft-replace-unsure": { label: "Draft, replace: failed unsure; never retried", sel: true, tall: true, covers: ["async_task cannot prove the write"], render: D({ ...N, mode: "replace", state: "unsure" }) },
    "draft-replace-readback": { label: "Draft, replace: Notion changed the text after the write", sel: true, tall: true, covers: ["changed follow-up"], render: D({ ...N, mode: "replace", state: "readback" }) },
    "draft-replace-undo": { label: "Draft, replace: Undo available while nobody else edited", sel: true, tall: true, covers: ["notion-restore-version"], render: D({ ...N, mode: "replace", state: "undo" }) },
    "draft-replace-undo-gone": { label: "Draft, replace: Undo not available, edited since", sel: true, tall: true, covers: ["restore would undo others' edits"], render: D({ ...N, mode: "replace", state: "undo-gone" }) },
    "draft-append": { label: "Draft, append: only the new text, with the last lines of the page", sel: true, tall: true, covers: ["insert_content at the end"], render: D({ ...N, mode: "append" }) },
    "draft-append-confluence": { label: "Draft, append in Confluence: Undo writes the earlier version back", sel: true, tall: true, covers: ["updateConfluencePage with the base body"], render: D({ ...C, mode: "append", state: "undo" }) },
  }),
});
