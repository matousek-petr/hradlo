"use strict";
// The guide: chapters with steps in a column on the right. It marks the control that a step is
// about and ticks the step off when the user does it. It never gives a command by itself, on
// the real layout everything is done by the user. The chapters are in chapters.js.

let guideOpen = null, guideKey = null;               // null = not decided yet
const guide = $("#guide"), pointer = $("#pointer");
/// Where the user is; kept when the page is loaded again, such as after a change of the language
const place = {chapter:null, step:null};
const learned = new Set((passed.get("learned") || (document.cookie.match(/(?:^|; )learned=([a-z.]+)/) || [])[1] || "").split(".").filter(Boolean));
let before = null;                                  // value of `done` when the step began

const chapterOf = id => CHAPTERS.find(c => c.id === id);
const nextStep = c => c.steps.find(s => !learned.has(s.id));
const needOf = (c, s) => { const n = NEEDS[s && s.needs || c.needs]; return n && !n.met() ? n : null; };
/// The chapter to go on with: a new plan needs tracks and locomotives first
const nextChapter = () => chapterOf(!plan.sections.length ? "editor" : !plan.locomotives.length ? "locos" : null) || CHAPTERS.find(nextStep);
const valueOf = s => { try { return s.done(); } catch { return null; } };

/// It opens by itself only where nothing can go yet, and in the example of a new user
const isExample = () => plan.name === say("Example", "Ukázka", "Beispiel");
const guideNeeded = () => state.upkeep.guide && state.control !== "watch" && (!plan.locomotives.length || !plan.sections.some(u => u.sensor !== null) || isExample() && state.simulator && !Object.keys(state.upkeep.locomotives).length);

function rememberGuide() {
  const text = [...learned].join(".");
  document.cookie = `learned=${text}; path=/; max-age=31536000; SameSite=Strict`;
  if (window.hasBoard) window.ipc.postMessage(`learned ${text}`);
  sessionStorage.setItem("guide", JSON.stringify([guideOpen, place.chapter, place.step]));
}
function goTo(chapter, step = null) {
  const c = chapterOf(chapter);
  place.chapter = c ? c.id : null;
  const s = c && (c.steps.find(s => s.id === step) || nextStep(c) || c.steps[0]);
  place.step = s ? s.id : null;
  before = s && s.done ? valueOf(s) : null;
  rememberGuide(); renderGuide();
  // on a small screen the control may be under the guide or outside the window
  const e = (s && s.at || []).map(elementAt).find(e => e && e.getClientRects().length);
  if (e && !boxOf(e) && !document.querySelector("dialog[open]")) e.scrollIntoView({block:"center"});
}
/// The step is done or read, the next one follows
function learn(s) {
  const c = chapterOf(place.chapter), i = c.steps.indexOf(s);
  learned.add(s.id);
  const next = c.steps.slice(i + 1).find(s => !learned.has(s.id));
  goTo(c.id, (next || s).id);
}
function openGuide(open) {
  guideOpen = open; guideKey = null;
  document.body.classList.toggle("guided", open);
  guide.hidden = !open;
  if (!open) { pointer.hidden = true; command("guide 0", true); }
  rememberGuide(); renderGuide(); showView();
}
function refreshGuide() {
  if (guideOpen === null && state.connected) {
    const [open, chapter, step] = JSON.parse(sessionStorage.getItem("guide") || "[]");
    guideOpen = open ?? guideNeeded();
    if (guideOpen) { openGuide(true); if (chapterOf(chapter)) goTo(chapter, step); }
  }
  if (guideOpen) renderGuide();
}

function renderGuide() {
  if (!guideOpen || !state) return;
  const c = chapterOf(place.chapter), step = c && c.steps.find(s => s.id === place.step), need = c && needOf(c, step);
  const key = JSON.stringify([place, [...learned], need && need.chapter, state.simulator, !c && nextChapter()?.id]);
  if (key === guideKey) return;
  guideKey = key;
  const focused = guide.contains(document.activeElement);
  const button = (textContent, onclick, className = "") => html("button", {type:"button", textContent, onclick, className});
  const mark = (done, e) => { if (done) e.append(html("span", {className:"tick", role:"img", ariaLabel:say("done", "hotovo", "erledigt")}, icon("done"))); return e; };
  const close = button(say("Close", "Zavřít", "Schließen"), () => openGuide(false));
  const real = (!c || c.moves) && !state.simulator ? [html("p", {className:"real", textContent:say("This is the real layout, the steps move real trains and switches. The simulator is on the start screen.", "Tohle je skutečné kolejiště, kroky hýbou skutečnými vlaky a výhybkami. Simulátor je na úvodní obrazovce.", "Das ist die echte Anlage, die Schritte bewegen echte Züge und Weichen. Der Simulator ist auf dem Startbildschirm.")})] : [];
  if (!c) {
    const next = nextChapter();
    guide.replaceChildren(html("div", {className:"top"}, html("h2", {textContent:say("Guide", "Průvodce", "Einführung")}), close), ...real,
      html("ol", {}, ...CHAPTERS.map((c, i) => {
        const done = c.steps.filter(s => learned.has(s.id)).length, b = button("", () => goTo(c.id), "entry");
        b.append(html("span", {textContent:`${i + 1}. ${c.name}`}));
        return html("li", {}, done === c.steps.length ? mark(true, b) : (b.append(html("span", {className:"count", textContent:`${done}/${c.steps.length}`})), b));
      })),
      next ? html("div", {className:"actions"}, button(learned.size ? say("Continue", "Pokračovat", "Weiter") : say("Begin", "Začít", "Beginnen"), () => goTo(next.id), "primary"))
        : html("p", {textContent:say("All chapters are done.", "Všechny kapitoly jsou hotové.", "Alle Kapitel sind erledigt.")}));
  } else {
    const i = c.steps.indexOf(step), all = CHAPTERS.indexOf(c), finished = !nextStep(c), following = CHAPTERS[all + 1];
    guide.replaceChildren(html("div", {className:"top"}, html("button", {type:"button", onclick:() => goTo(null)}, icon("back"), say("Chapters", "Kapitoly", "Kapitel")), close),
      html("h2", {textContent:`${all + 1}. ${c.name}`}), ...real,
      html("ol", {}, ...c.steps.map((s, k) => {
        const b = button("", () => goTo(c.id, s.id), "entry"), li = html("li", {className:s === step ? "now" : ""}, b);
        b.append(html("span", {textContent:s.name})); mark(learned.has(s.id), b);
        if (s === step) {
          b.setAttribute("aria-current", "step");
          li.append(html("p", {textContent:s.text}),
            ...(need ? [html("p", {className:"need", textContent:need.text}), ...(need.chapter === c.id ? [] : [button(chapterOf(need.chapter).name, () => goTo(need.chapter))])] : []),
            html("div", {className:"actions"}, ...(k ? [button(say("Back", "Zpět", "Zurück"), () => goTo(c.id, c.steps[k - 1].id))] : []),
              ...(finished && i === c.steps.length - 1 ? [following ? button(say("Next chapter", "Další kapitola", "Nächstes Kapitel"), () => goTo(following.id), "primary") : button(say("Chapters", "Kapitoly", "Kapitel"), () => goTo(null), "primary")]
                : [button(say("Next", "Další", "Weiter"), () => { learned.add(s.id); goTo(c.id, (c.steps[k + 1] || nextStep(c) || s).id); }, "primary")])));
        }
        return li;
      })));
  }
  const now = guide.querySelector(".now");
  if (now) now.scrollIntoView({block:"nearest"}); else guide.scrollTop = 0;
  if (focused) (guide.querySelector(".primary") || guide.querySelector("button")).focus({preventScroll:true});
}

// --- the marked control
const boxOf = e => {
  if (!e || !e.getClientRects().length) return null;
  const r = e.getBoundingClientRect(), x = r.x + r.width / 2, y = r.y + r.height / 2;
  // not the one that is scrolled out of its part, or covered by a dialog
  for (let p = e.parentElement; p && p !== document.body; p = p.parentElement) {
    if (getComputedStyle(p).overflow === "visible") continue;
    const o = p.getBoundingClientRect();
    if (x < o.x - 1 || x > o.right + 1 || y < o.y - 1 || y > o.bottom + 1) return null;
  }
  const open = document.querySelector("dialog[open]");
  const g = guide.getBoundingClientRect(), covered = x > g.x && y > g.y && y < g.bottom;
  return open && !open.contains(e) || covered || x < 0 || y < 0 || x > innerWidth || y > innerHeight ? null : r;
};
const elementAt = a => { try { return typeof a === "string" ? document.querySelector(a) : a() || null; } catch { return null; } };
let marked = null;                                   // [the control, whether it is the one the step is about]
function followGuide() {
  if (!guideOpen || !state || !plan) return;
  document.documentElement.style.setProperty("--guide-top", `${Math.max(0, $(".stage").getBoundingClientRect().top)}px`);
  const c = chapterOf(place.chapter), s = c && c.steps.find(s => s.id === place.step);
  marked = null;
  let r = null;
  for (const [i, a] of (s && s.at || []).entries()) {
    const e = elementAt(a);
    if (e && (r = boxOf(e))) { marked = [e, i === 0]; break; }
  }
  pointer.hidden = !r;
  if (r) {
    // a whole part of the window is marked inside its edges
    const by = r.width > 260 && r.height > 160 ? -2 : 3;
    Object.assign(pointer.style, {left:`${r.x - by}px`, top:`${r.y - by}px`, width:`${r.width + 2 * by}px`, height:`${r.height + 2 * by}px`});
  }
  if (!s || !s.done) return;
  const now = valueOf(s);
  if (now === before) return;
  before = now;
  if (now) learn(s);
}
setInterval(followGuide, 200);
document.addEventListener("click", e => {
  if (!guideOpen || !place.step || guide.contains(e.target)) return;
  const s = chapterOf(place.chapter).steps.find(s => s.id === place.step), target = s.click && elementAt(s.at[0]);
  if (target && target.contains(e.target)) setTimeout(() => { if (place.step === s.id) learn(s); });
}, true);

// An open dialog makes the rest of the page dead, so the guide moves into it and back. Some
// dialogs are drawn again while they are open, which takes the guide out.
function placeGuide() {
  const home = document.querySelector("dialog[open]") || document.body;
  if (guide.parentElement !== home) { const at = guide.scrollTop; home.append(pointer, guide); guide.scrollTop = at; followGuide(); }
}
for (const d of document.querySelectorAll("dialog")) new MutationObserver(placeGuide).observe(d, {childList:true, attributes:true, attributeFilter:["open"]});

$("#firstSteps").onclick = () => openGuide(true);
