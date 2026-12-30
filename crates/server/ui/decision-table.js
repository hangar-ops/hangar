// The decision table: the owner's own rules for an automation's cases (`decision_table:` in its file). The card on
// the automation's page lists the rows with Remove; Make it a rule… on a decision a run was given turns it into a
// row. Every change shows the exact lines first and is written only with the file's hash as shown.

import { api, post } from "./api.js";
import { html, v, card, btn, tbl, lnk, pill, chip, diff, field, select, check, input, grid, kv, alert } from "./components.js";
import { dialog, toast, ago } from "./page.js";
import { usd } from "./utils.js";

const lines = (text) => text.split("\n").filter(Boolean).map((l) => [l[0] === "+" || l[0] === "-" ? l[0] : "", l.replace(/^[+-] ?/, "")]);
export const OUTCOME = { hold: ["holds it for you", "warn"], never: ["never proposed", "bad"], tell: ["tells the run", "info"] };
const FROM = { signal: "one of your decisions", run: "a re-run's note", case: "a case you closed" };
/** Where a row came from, linked when it can be opened (a run's note, a case). */
const from = (src) => {
  const [kind, id] = (src || "").split(":");
  const words = FROM[kind] || "one of your decisions";
  return kind === "run" ? lnk(words, `#/runs/${id}`) : kind === "case" ? lnk(words, `#/cases/${id}`) : words;
};
const about = (r) => html`${r.about.map((w) => chip(w))}`;

/** The automation page's card for `rows` (its `decision_table`), with Remove on each. */
export function tableCard(auto, rows = []) {
  const body = rows.length
    ? tbl(["Rule", ""], rows.map((r, i) => [
      html`<div class="chipset">${pill(...OUTCOME[r.outcome])}<span class="muted">when the case is about</span>${about(r)}<span class="muted">·</span>${r.action ? html`<span class="mono">${r.action}</span>` : html`<span class="muted">any draft</span>`}</div><div>“${r.words}”</div>${r.from ? html`<div class="muted">from ${from(r.from)}</div>` : ""}`,
      btn("Remove", { cls: "sm", icon: "x", data: { dt: "remove", i: String(i), auto } }),
    ]))
    : html`<div class="empty-line">No rows yet. On a run's “Your earlier decisions it was given”, Make it a rule turns one of your decisions into a row here.</div>`;
  return card({ icon: "check", title: "Decision table", tag: rows.length || "", body,
    note: html`Your own decisions, kept as rules in <span class="mono">automation.yaml</span> under <span class="mono">decision_table</span>. A row applies when every one of its words is in the case (its title, inputs, event or case). It only ever restricts: it holds a draft for you, keeps one from being proposed, or tells the run what it must do. When rows disagree, never proposed wins, then held.` });
}

/** The run page's card for the rows a run was held to (`context.table`), or "" when none applied. */
export function appliedCard(r) {
  const rows = r.context?.table || [];
  if (!rows.length) return "";
  return card({ icon: "check", title: "Your decision table, applied", tag: rows.length,
    body: tbl(["Then", "When the case is about", "Your words"], rows.map((x) => [pill(...OUTCOME[x.outcome]), about(x), html`“${x.words}”${x.action ? html` <span class="muted">(${x.action})</span>` : ""}`])),
    note: html`Rows of ${lnk(`${r.automation_id}'s decision table`, `#/automations/${r.automation_id}`)} whose words were all in this case when it started. The run was told them as rules; a row added since holds its drafts too.` });
}

/** Write a previewed change with its hash; the toast says where. Resolves true when it was written. */
async function write(auto, path, body, hash, said) {
  try {
    await post(`/automations/${auto}/${path}`, { ...body, hash });
  } catch (e) { toast(`Not changed: ${e.message}`, "bad"); return false; }
  toast(said, "ok");
  return true;
}

/** Wire Remove on the card inside `root`; `redraw` runs after a change was written. */
export function bindTable(root, auto, rows, redraw) {
  root.querySelectorAll("[data-dt=remove]").forEach((b) => {
    b.onclick = async () => {
      const i = Number(b.dataset.i);
      const body = { index: i, row: rows[i] };
      let dry;
      try {
        dry = await post(`/automations/${auto}/decision-table/remove`, { ...body, dry_run: true });
      } catch (e) { toast(`Not removed: ${e.message}`, "bad"); return; }
      const d = await dialog(`Remove this row from ${auto}'s decision table?`, html`<div>Hangar removes these lines from <span class="mono">${dry.file}</span>:</div>${diff(lines(dry.diff))}<div class="muted">Runs started after this are no longer held to it. The decision it came from is still yours, and can be given to a run as a precedent.</div>`,
        html`${btn("Cancel", { kind: "quiet", data: { act: "no" } })}${btn("Remove", { kind: "primary", icon: "x", data: { act: "yes" } })}`, { icon: "check", wide: true });
      if (d?.act !== "yes") return;
      if (await write(auto, "decision-table/remove", body, dry.hash, `Row removed · saved to ${dry.file}`)) redraw();
    };
  });
}

/** The row the form in `el` describes. */
function rowOf(el, draft) {
  const val = (n) => el.querySelector(`[name="${n}"]`)?.value ?? "";
  const outcome = val("outcome");
  const action = outcome === "tell" ? "" : val("action");
  return {
    about: draft.words.filter((w) => el.querySelector(`[name="about:${w}"]`)?.checked),
    ...(action ? { action } : {}),
    outcome,
    words: val("words").trim(),
    ...(draft.row.from ? { from: draft.row.from } : {}),
  };
}

/** Make one of the decisions run `runId` was given (`source`) a row of `auto`'s decision table: the row Hangar made
 *  from it, which the owner changes, and the exact lines, kept up to date as they do. Resolves true when added. */
export async function makeRule(runId, auto, source) {
  let draft;
  try {
    draft = await api(`/runs/${runId}/rule?source=${encodeURIComponent(source)}`);
  } catch (e) { toast(`Not made: ${e.message}`, "bad"); return false; }
  const r = draft.row;
  let shown = null;
  const body = html`<div class="snz">
    ${field("Then", select([["hold", "Hold a draft like this for me, even if it could go on its own"], ["never", "Never propose a draft like this"], ["tell", "Tell the run, as a rule it must follow"]], r.outcome, { name: "outcome" }))}
    ${field("When the case is about", html`<div class="chipset">${draft.words.map((w) => check(w, r.about.includes(w), { name: `about:${w}` }))}</div>`, { help: "Every word you tick must be in the case: its title, inputs, event or case. The words are the decision's; tick only those every case like it has." })}
    ${field("Draft", select([...(r.action ? [[r.action, `${r.action} (the draft you rejected)`]] : []), ["", "any draft"], ...draft.actions.filter((a) => a !== r.action).map((a) => [a, a])], r.action || "", { name: "action" }), { help: "Tell the run applies to the whole run, not one draft." })}
    ${field("Your words", input(r.words, { name: "words" }), { help: "What a held or refused draft says, and what the run is told. From your decision; edit freely." })}
    <div data-dt-preview><div class="muted">Showing the exact lines…</div></div>
    <div class="snz-note">A row only restricts what the automation does; it never lets anything go on its own. Remove it on the automation's page.</div></div>`;
  const onOpen = (el) => {
    const slot = el.querySelector("[data-dt-preview]");
    const add = el.querySelector("[data-act=yes]");
    let n = 0;
    const refresh = async () => {
      const mine = ++n;
      const row = rowOf(el, draft);
      add.disabled = true;
      try {
        const dry = await post(`/automations/${auto}/decision-table`, { row, dry_run: true });
        if (mine !== n) return;
        shown = { row, hash: dry.hash, file: dry.file };
        slot.innerHTML = v(html`<div>Hangar adds these lines to <span class="mono">${dry.file}</span>:</div>${diff(lines(dry.diff))}`);
        add.disabled = false;
      } catch (e) {
        if (mine !== n) return;
        shown = null;
        slot.innerHTML = v(html`<div class="err">${e.message}</div>`);
      }
    };
    // Your words are shown again once you pause typing; every other field at once.
    let timer = null;
    el.addEventListener("change", (e) => { if (e.target.name !== "words") refresh(); });
    el.addEventListener("input", (e) => {
      if (e.target.name !== "words") return;
      // A preview already asked for is of the old words: it must not enable Add.
      n++;
      shown = null;
      add.disabled = true;
      clearTimeout(timer);
      timer = setTimeout(refresh, 250);
    });
    refresh();
  };
  const d = await dialog("Make this decision a rule", body, html`${btn("Cancel", { kind: "quiet", data: { act: "no" } })}${btn("Add the row", { kind: "primary", icon: "check", data: { act: "yes" } })}`, { icon: "check", wide: true, onOpen });
  if (d?.act !== "yes" || !shown) return false;
  return write(auto, "decision-table", { row: shown.row }, shown.hash, `Row added to ${auto}'s decision table · saved to ${shown.file}`);
}

/** The draft check's card (`draft_check`), under the table: whether it is on, and what it did this month. */
export function checkCard(auto, c) {
  const on = c.on;
  const n = (k, one, many) => `${k} ${k === 1 ? one : many}`;
  const rec = c.record || { decided: 0, rules: [] };
  const record = on && rec.decided
    ? html`${rec.costly ? html`<div class="pad">${alert(`You sent ${rec.decided - rec.agreed} of the ${rec.decided} drafts it flagged as written.`, html`Of the drafts it flagged in the last 90 days, you agreed with ${rec.agreed === 1 ? "one" : rec.agreed}. It may cost more than it saves here: ${rec.misread ? "reword the rule it misreads below, or turn it off" : "turn it off, or keep it for the drafts it does catch"}.`, "warn")}</div>` : ""}
      ${tbl(["Your rule it flagged drafts by", ["You agreed", "num"]], rec.rules.map((r) => [
        html`“${r.rule.words}”${r.rule.kind === "decision" ? html` <span class="muted">(an earlier decision)</span>` : ""}${r.misread ? html`<div class="warn">you sent every one it flagged as written: reword it, or remove it</div>` : ""}`,
        `${r.agreed} of ${r.flagged}`,
      ]))}`
    : "";
  const body = on
    ? html`${grid(3, [
      kv("This month", n(c.runs, "run with drafts checked", "runs with drafts checked"), `${c.flagged} flagged · ${c.unchecked} could not be checked · both wait for you`),
      kv("Cost", c.spend.calls ? usd(c.spend.usd) : "none yet", `${c.by} · in Spend as draft checks`),
      kv("Last held", c.last_flagged ? lnk(c.last_flagged.subject || "a draft", `#/inbox/${c.last_flagged.draft_id}`) : "none this month", c.last_flagged ? ago(c.last_flagged.at) : ""),
    ])}${record}`
    : html`<div class="pad"><div>A row holds only drafts whose case has every one of its words. The draft check also reads what each draft says beside these rows and the earlier decisions its run was given, and holds one that may go against them.</div><div class="muted">One AI call per run with drafts, when there are rows or earlier decisions to check against, on ${c.by}, with no tools.${c.spend.calls ? html` This month so far: ${usd(c.spend.usd)} over ${c.spend.calls} calls.` : ""}</div></div>`;
  return card({ icon: "shield", title: "Draft check", aside: on ? "on" : "off",
    right: btn(on ? "Turn off…" : "Turn on…", { cls: "sm", kind: on ? "quiet" : "", data: { dc: on ? "off" : "on", auto } }),
    body,
    note: on ? html`${rec.decided ? "Your decisions on the drafts it flagged in the last 90 days: you agree when you reject or change one, and not when you send it as written. A draft it flagged by several rules counts for each; a rule you reword starts again. " : ""}A draft it flags waits for you, whatever its policy, with the rule and the reason. It can miss: the rows above and your permissions stay the limits. Set by <span class="mono">draft_check: true</span> in <span class="mono">automation.yaml</span>.` : "" });
}

/** Fill `slot` with the draft check's card and wire Turn on… / Turn off…; `redraw` runs after a change. */
export async function showCheck(slot, auto, redraw) {
  if (!slot) return;
  let c;
  try { c = await api(`/automations/${auto}/draft-check`); } catch (e) {
    slot.innerHTML = v(card({ icon: "shield", title: "Draft check", body: html`<div class="empty-line">Could not load it: ${e.message}</div>` }));
    return;
  }
  slot.innerHTML = v(checkCard(auto, c));
  const b = slot.querySelector("[data-dc]");
  if (!b) return;
  b.onclick = async () => {
    const on = b.dataset.dc === "on";
    let dry;
    try {
      dry = await post(`/automations/${auto}/draft-check`, { on, dry_run: true });
    } catch (e) { toast(`Not changed: ${e.message}`, "bad"); redraw(); return; }
    const what = on
      ? html`<div>From its next run, each run with drafts makes one more AI call on ${c.by}, with no tools, counted in Spend as draft checks${c.rules ? "" : ". With no rows in its table, only runs given earlier decisions are checked"}.</div><div class="muted">A draft it flags waits for you, even when its policy is auto or send unless you stop it. A check that cannot be done holds that run's automatic drafts the same way. It never sends, refuses or changes a draft, and it does not switch autopilot back.</div>`
      : html`<div class="muted">From its next run, drafts are no longer checked. Drafts already held stay in the Inbox for you.</div>`;
    const d = await dialog(on ? `Check ${auto}'s drafts before they reach you?` : `Stop checking ${auto}'s drafts?`,
      html`<div class="stack"><div>Hangar ${on ? "adds this line to" : "removes this line from"} <span class="mono">${dry.file}</span>:</div>${diff(lines(dry.diff))}${what}</div>`,
      html`${btn("Cancel", { kind: "quiet", data: { act: "no" } })}${btn(on ? "Turn on" : "Turn off", { kind: "primary", icon: on ? "check" : "x", data: { act: "yes" } })}`, { icon: "shield", wide: true });
    if (d?.act !== "yes") return;
    if (await write(auto, "draft-check", { on }, dry.hash, `Draft check ${on ? "on" : "off"} · saved to ${dry.file}`)) redraw();
  };
}
