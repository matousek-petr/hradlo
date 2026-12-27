"use strict";
const $ = s => document.querySelector(s);
const NS = "http://www.w3.org/2000/svg";
let plan = null, version = 0, mistakes = {}, state = null, lastState = 0;   // state = last state sent by the program, lastState = when it came
let editor = null;                                   // unfinished edit of the plan (editor.js)
const dragging = {};

/// For requests that may start a train: the program refuses them if Stop came before them
const drivingHeaders = () => ({"X-Hradlo-Panel":"1", ...(state ? {"X-Hradlo-Stops":state.stops} : {})});
async function command(p, quiet) {
  try {
    const o = await fetch("/command", {method:"POST", headers:drivingHeaders(), body:p});
    if (o.ok) return true;
    const t = await o.text();
    if (!quiet) {
      const kind = /^(?:(OCCUPIED|CONFIRM): )?/.exec(t);
      ask(kind[1], capital(t.slice(kind[0].length)), kind[1] ? p + " 1" : null);
    }
  } catch { if (!quiet) ask(null, say("The program does not respond, the command did not get through.", "Program neodpovídá, povel neprošel.", "Das Programm antwortet nicht, der Befehl kam nicht an.")); }
  return false;
}
let toastTimer, askTimer, loading = false;
// kept here, because a dialog that is drawn again takes them out of the page
const toastBox = $("#toast"), askBox = $("#ask");
const placeMessages = () => { placeToast(); placeAsk(); };
/// An open dialog covers the page, so the message has to be inside
const placeToast = () => (document.querySelector("dialog[open]") || document.body).append(toastBox);
for (const d of document.querySelectorAll("dialog")) d.addEventListener("close", placeMessages);
function toast(text) {
  const t = toastBox;
  t.querySelector("span").textContent = text;
  placeToast();
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => t.hidden = true, 7000);
}
/// A refused command in the middle of the plan, with `retry` a question. The plan is dimmed and
/// slightly blurred under it but keeps its colors, to be seen where the trains are. "Stop" is not covered.
function ask(kind, text, retry) {
  const a = askBox, [yes, no] = a.querySelectorAll("button");
  a.classList.toggle("question", !!retry);
  a.querySelector("b").textContent = kind === "OCCUPIED" && retry.startsWith("turntable ") ? say("A train may stand on the edge of the bridge", "Na okraji mostu může stát vlak", "Am Rand der Brücke kann ein Zug stehen")
    : kind === "OCCUPIED" ? say("The switch is in an occupied section", "Výhybka je v obsazeném úseku", "Die Weiche liegt in einem besetzten Abschnitt")
    : retry ? say("Confirm the command", "Potvrďte povel", "Befehl bestätigen") : say("The command was not carried out", "Povel se neprovedl", "Der Befehl wurde nicht ausgeführt");
  a.querySelector("span").textContent = text;
  yes.hidden = !retry;
  yes.textContent = kind === "OCCUPIED" ? say("Move it anyway", "Přesto přestavit", "Trotzdem stellen") : say("Do it anyway", "Provést přesto", "Trotzdem ausführen");
  yes.onclick = async () => { closeAsk(); if (await command(retry) && /^(route|shunt) /.test(retry)) selectStart(null); };
  no.textContent = retry ? say("Cancel", "Zrušit", "Abbrechen") : say("Close", "Zavřít", "Schließen");
  no.onclick = closeAsk;
  a.hidden = false;
  $("#plan").classList.add("asking");
  placeAsk();
  clearTimeout(askTimer);
  askTimer = setTimeout(closeAsk, retry ? 15000 : 7000);
}
function closeAsk() { askBox.hidden = true; $("#plan").classList.remove("asking"); }
/// Over the plan, or in the middle of the window when a dialog covers it or it is not all in sight
function placeAsk() {
  const a = askBox, dialog = document.querySelector("dialog[open]"), place = $(".workspace");
  if (a.hidden) return;
  (dialog || place).append(a);
  a.classList.remove("floating");
  const r = a.getBoundingClientRect(), w = place.getBoundingClientRect();
  a.classList.toggle("floating", !!dialog || r.top < Math.max(0, w.top) || r.bottom > Math.min(innerHeight, w.bottom));
}
// a click into the plan under a question only closes it, it must not move anything else
$("#plan").addEventListener("click", e => {
  if (askBox.hidden) return;
  if (askBox.classList.contains("question")) { e.stopPropagation(); e.preventDefault(); }
  closeAsk();
}, true);
function svg(tag, attrs, parent) {
  const e = document.createElementNS(NS, tag);
  for (const k in attrs) e.setAttribute(k, attrs[k]);
  if (parent) parent.append(e);
  return e;
}
function html(tag, attrs, ...children) {
  const e = document.createElement(tag);
  Object.assign(e, attrs); e.append(...children);
  return e;
}
/// Thin marks on buttons, drawn like those of the zoom: characters for them look different in every system
const ICONS = {close:"M6 6l12 12M18 6L6 18", up:"M6 15l6-6 6 6", back:"M15 6l-6 6 6 6", done:"M5 12.5l4.5 4.5L19 7.5", dots:"M5 12h.01M12 12h.01M19 12h.01", way:"M5 4v16l15-8z"};
function icon(name, more = "") {
  const e = svg("svg", {viewBox:"0 0 24 24", class:`icon ${more}`.trim(), "aria-hidden":true});
  svg("path", {d:ICONS[name]}, e);
  return e;
}
/// A button with a mark only, the title says what it does
const iconButton = (name, title, onclick, attrs) => html("button", {type:"button", className:"only", title, ariaLabel:title, onclick, ...attrs}, icon(name));
let sectionViews = [], switchViews = [], signalViews = [], labelViews = [], canvas = null;
const CHAMFER = 20;
/// Chamfers a right-angled (or sharper) joint a-p-b: returns the points where the slanted
/// part starts and ends. A gentler bend, such as a switch branch, stays (null).
/// `share` = the largest part of a leg the chamfer may take.
function chamfer(a, p, b, share) {
  const u = [a[0] - p[0], a[1] - p[1]], v = [b[0] - p[0], b[1] - p[1]], lu = Math.hypot(...u), lv = Math.hypot(...v);
  // deviating from straight by up to 70 degrees is fine
  if (!lu || !lv || (u[0] * v[0] + u[1] * v[1]) / (lu * lv) < -.342) return null;
  const d = Math.min(CHAMFER, lu * share, lv * share);
  return [[p[0] + u[0] / lu * d, p[1] + u[1] / lu * d], [p[0] + v[0] / lv * d, p[1] + v[1] / lv * d]];
}
/// Polyline with chamfered corners. `before` and `after` are points of adjoining tracks:
/// each of the two then draws its own half of the chamfer at the joint.
function polyline(c, share = .5, before = null, after = null) {
  const n = c.length - 1, middle = ([a, b]) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
  const z = before && chamfer(before, c[0], c[1], share), k = after && chamfer(c[n - 1], c[n], after, share);
  const b = z ? [middle(z), z[1]] : [c[0]];
  for (let i = 1; i < n; i++) b.push(...(chamfer(c[i - 1], c[i], c[i + 1], share) || [c[i]]));
  b.push(...(k ? [k[0], middle(k)] : [c[n]]));
  return "M" + b.map(x => x.join(" ")).join("L");
}
const linesPath = lines => lines.map(c => c.length > 1 ? polyline(c) : `M${c[0].join(" ")}`).join("");
/// Lines of a section, chamfered also where they meet another line
function sectionPath(p, u) {
  const ends = p.sections.flatMap(o => o.lines).flatMap(c => [[c, 0, c[0], c[1]], [c, 1, c[c.length - 1], c[c.length - 2]]]);
  const neighbor = (c, end, b) => {
    if (p.switches.some(v => v.symbols.some(z => Math.hypot(z.x - b[0], z.y - b[1]) < 12))) return null;
    const s = ends.filter(k => !(k[0] === c && k[1] === end) && Math.hypot(k[2][0] - b[0], k[2][1] - b[1]) < 1.5);
    return s.length === 1 ? s[0][3] : null;
  };
  return u.lines.map(c => polyline(c, .5, neighbor(c, 0, c[0]), neighbor(c, 1, c[c.length - 1]))).join("");
}
const sectionTitle = u => (u.name || say("Section", "Úsek", "Abschnitt")) + (u.sensor ? ` (${say("sensor", "snímač", "Melder")} ${u.sensor})` : say(" (no sensor)", " (bez snímače)", " (kein Melder)"));
const onKey = f => e => { if (!editor && (e.key === "Enter" || e.key === " ")) { e.preventDefault(); f(); } };

/// Distance of a point from a section of the plan
function distance([x, y], u) {
  return Math.min(...u.lines.flatMap(c => c.slice(1).map((b, i) => {
    const [ax, ay] = c[i], dx = b[0] - ax, dy = b[1] - ay;
    const t = Math.max(0, Math.min(1, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy || 1)));
    return Math.hypot(x - ax - t * dx, y - ay - t * dy);
  })));
}
/// Rectangle around the whole plan
function bounds(p, margin) {
  const b = [...p.sections.flatMap(u => u.lines.flat()), ...p.switches.flatMap(v => v.symbols.map(z => [z.x, z.y])),
    ...p.labels.flatMap(n => [[n.x - n.text.length * 5, n.y], [n.x + n.text.length * 5, n.y]]), ...p.signals.map(n => [n.x, n.y]),
    ...(p.turntables || []).flatMap(t => [[t.x - t.radius, t.y - (t.travel ?? t.radius)], [t.x + t.radius, t.y + (t.travel ?? t.radius)]])];
  if (!b.length) b.push([0, 0], [1200, 500]);
  const x = b.map(a => a[0]), y = b.map(a => a[1]);
  const x0 = Math.min(...x) - margin, y0 = Math.min(...y) - margin;
  return [x0, y0, Math.max(...x) + margin - x0, Math.max(...y) + margin - y0];
}
/// End of the slanted leg of a switch. Lies right on the drawn track, so that the symbol
/// connects to it whatever its slope; without a track the slope is 1:2.
function branchEnd(p, x, y, sx, sy) {
  const goal = [x + 10 * sx, y + 20 * sy];
  let n = [16, goal];
  for (const c of p.sections.flatMap(u => u.lines)) c.slice(1).forEach((b, i) => {
    const a = c[i], dx = b[0] - a[0], dy = b[1] - a[1];
    if (!dy) return;
    const t = Math.max(0, Math.min(1, ((goal[0] - a[0]) * dx + (goal[1] - a[1]) * dy) / (dx * dx + dy * dy)));
    const k = [a[0] + t * dx, a[1] + t * dy], d = Math.hypot(k[0] - goal[0], k[1] - goal[1]);
    if (d < n[0] && (k[0] - x) * sx >= 0 && (k[1] - y) * sy >= 5) n = [d, k];
  });
  return n[1];
}
/// Buffer stops at those ends of a dead-end track that connect to nothing
function bufferStops(p, u) {
  return u.lines.flatMap(c => [[c[0], c[1]], [c[c.length - 1], c[c.length - 2]]]).filter(([k]) =>
    !p.sections.some(o => o !== u && distance(k, o) < 6) && !isPort(p, k) && !p.switches.some(v => v.symbols.some(z => Math.hypot(z.x - k[0], z.y - k[1]) < 26)))
    .map(([k, from]) => {
      const l = Math.hypot(k[0] - from[0], k[1] - from[1]) || 1, nx = -(k[1] - from[1]) / l * 7, ny = (k[0] - from[0]) / l * 7;
      return `M${k[0] - nx} ${k[1] - ny}L${k[0] + nx} ${k[1] + ny}`;
    }).join("");
}
/// A track used only for shunting is dashed: a dead end without main signals
function isSiding(p, u) {
  return u.dead_end && !p.signals.some(n => !n.shunting && distance([n.x, n.y], u) < 3);
}
/// Legs of a switch symbol from its center: the common one, the straight and the diverging one
const switchLegs = (p, {x, y, right, down, slanted}) => {
  const sx = right ? 1 : -1, sy = down ? 1 : -1;
  return slanted ? [branchEnd(p, x, y, -sx, sy), branchEnd(p, x, y, sx, -sy), [x + 12 * sx, y]]
    : [[x - 12 * sx, y], [x + 12 * sx, y], branchEnd(p, x, y, sx, sy)];
};
const TILE = 40;
/// Short lines across the tracks where two sections meet, except at switches
function joints(p) {
  const ends = p.sections.flatMap((u, i) => u.lines.flatMap(c => [[i, c[0], c[1]], [i, c[c.length - 1], c[c.length - 2]]]));
  return ends.filter(([i, k]) => ends.some(([j, o]) => j > i && Math.hypot(o[0] - k[0], o[1] - k[1]) < 1.5)
    && !p.switches.some(v => v.symbols.some(z => Math.hypot(z.x - k[0], z.y - k[1]) < 12)))
    .map(([, k, from]) => {
      const l = Math.hypot(k[0] - from[0], k[1] - from[1]) || 1, nx = -(k[1] - from[1]) / l * 5, ny = (k[0] - from[0]) / l * 5;
      return `M${k[0] - nx} ${k[1] - ny}L${k[0] + nx} ${k[1] + ny}`;
    }).join("");
}
function draw(p, view) {
  const s = svg("svg", {role:"group", "aria-label":say("Layout plan", "Plán kolejiště", "Gleisplan")});
  // the desk made of tiles; the longest tracks run through the middle of theirs
  const middle = {};
  for (const [a, b] of p.sections.flatMap(u => u.lines).flatMap(c => c.slice(1).map((b, i) => [c[i], b]))) if (a[1] === b[1]) { const m = a[1] % TILE; middle[m] = (middle[m] || 0) + Math.abs(b[0] - a[0]); }
  const row = +(Object.entries(middle).sort((a, b) => b[1] - a[1])[0] || [0])[0];
  svg("path", {d:`M0 0H${TILE}V${TILE}`}, svg("pattern", {id:"tile", width:TILE, height:TILE, y:row - TILE / 2, patternUnits:"userSpaceOnUse"}, s));
  svg("rect", {x:-20000, y:-20000, width:40000, height:40000, class:"tiles", "pointer-events":"none"}, s);
  for (const u of p.sections) svg("path", {d:sectionPath(p, u), class:"bed"}, s);
  // legs of switches a little longer, so that no seam stays where two of them meet
  for (const m of p.switches.flatMap(v => v.symbols))
    svg("path", {d:switchLegs(p, m).map(([x, y]) => `M${m.x} ${m.y}L${m.x + (x - m.x) * 1.04} ${m.y + (y - m.y) * 1.04}`).join(""), class:"bed"}, s);
  sectionViews = p.sections.map((u, i) => {
    const g = svg("g", {class:"block", "data-list":"sections", "data-i":i}, s), d = sectionPath(p, u);
    svg("path", {d, class:isSiding(p, u) ? "siding" : ""}, g);
    if (u.dead_end) svg("path", {d:bufferStops(p, u)}, g);
    svg("path", {d, class:"hit"}, g);
    return {u, g, t:svg("title", {}, g)};
  });
  sectionViews.forEach(({g}, i) => g.onclick = () => { if (timetable) timetable.pick(i); else if (!editor && start !== null) setRoute(i); });
  routeLayer = svg("g", {class:"routes"}, s); routeKey = null;
  svg("path", {d:joints(p), class:"joints", "pointer-events":"none"}, s);
  labelViews = [];
  p.labels.forEach((n, i) => {
    // a track number lies on the track axis, the track is interrupted under it
    if (n.kind === "track") { const w = n.text.length * 11 + 8; svg("rect", {x:n.x - w / 2, y:n.y - 9, width:w, height:18, class:"backdrop"}, s); }
    const e = svg("text", {x:n.x, y:n.y, class:n.kind, "data-list":"labels", "data-i":i}, s);
    e.textContent = n.text;
    // the number has the color of its track
    if (n.kind === "track") labelViews.push({e, section:p.sections.findIndex(u => distance([n.x, n.y], u) < 6)});
  });
  drawTables(p, s);
  // masks lie under all symbols, so that they do not cut a leg of the next switch
  const masks = svg("g", {class:"switch"}, s);
  switchViews = p.switches.flatMap((v, i) => v.symbols.map((m, z) => {
    const g = svg("g", {class:"switch", tabindex:0, role:"button", "data-list":"switches", "data-i":i, "data-z":z}, s);
    const {x, y} = m, sx = m.right ? 1 : -1, sy = m.down ? 1 : -1;
    const [h, r, b] = switchLegs(p, m);
    const piece = ([kx, ky], from, to) => `M${x + (kx - x) * from} ${y + (ky - y) * from}L${x + (kx - x) * to} ${y + (ky - y) * to}`;
    const via = k => polyline([h, [x, y], k], 1);
    const t = svg("title", {}, g);
    svg("path", {d:[h, r, b].map(k => piece(k, 0, .95)).join(""), class:"mask"}, masks);
    const idle = svg("path", {class:"idle"}, g), active = svg("path", {class:"active"}, g);
    svg("circle", {cx:x + 2 * sx, cy:y + (m.slanted ? 0 : 6 * sy), r:15, class:"touch"}, g);
    const where = p.sections.reduce((a, u) => { const d = distance([x, y], u); return d < a[0] ? [d, u] : a; }, [20, null])[1];
    const shapes = {
      straight:[via(r), piece(b, m.slanted ? .6 : .42, 1)],
      branch:[via(b), piece(r, m.slanted ? .42 : .6, 1)],
      unknown:[via(r) + via(b), ""]};
    const toggle = () => editor || command(`switch ${v.address} ${(state.switches[v.address] ?? state.lastSwitches[v.address]) === true ? 0 : 1}`);
    g.onclick = toggle; g.onkeydown = onKey(toggle);
    return {v, g, t, active, idle, shapes, where};
  }));
  signalViews = p.signals.map((n, i) => {
    const g = svg("g", {tabindex:0, role:"button", "data-list":"signals", "data-i":i}, s), k = n.left ? -1 : 1, {x, y} = n;
    const t = svg("title", {}, g);
    if (n.shunting) svg("rect", {x:x - 8, y:y - 3, width:16, height:6, class:"backdrop"}, g);
    svg("path", {class:"mark flag", d:n.shunting ? `M${x - 4 * k} ${y - 7}L${x + 3 * k} ${y}L${x - 4 * k} ${y + 7}`
      : `M${x - 5 * k} ${y - 8}Q${x + 6 * k} ${y - 6} ${x + 6 * k} ${y}Q${x + 6 * k} ${y + 6} ${x - 5 * k} ${y + 8}Z`}, g);
    // a lamp on a post on the left of the track, on the right for the German one
    if (!n.shunting) for (const [look, side] of [["estw", 1], ["iecc", -1]]) {
      const h = y + 9 * k * side, lamp = x + 9 * k;
      svg("path", {class:`stem ${look}`, d:`M${x} ${y}V${h}H${lamp - 4 * k}`}, g);
      svg("path", {class:`mark post ${look}`, d:`M${lamp - 4} ${h}a4 4 0 1 0 8 0a4 4 0 1 0 -8 0Z`}, g);
    }
    const desk = deskSignal(n, g);
    svg("rect", {x:x - 13, y:y - 14, width:26, height:28, class:"touch"}, g);
    const toggle = () => editor || clickSignal(i);
    g.onclick = toggle; g.onkeydown = onKey(toggle);
    return {n, i, g, t, desk};
  });
  nameLayer = svg("g", {class:"names"}, s); nameKey = null;
  $("#plan").replaceChildren(s);
  canvas = s;
  setView(view);
  return s;
}
/// Signal of the relay desk: a button in the track, beside it on the right of the driver its
/// name and lamps. One that also permits shunting is a departure signal, and like on the real
/// desk it is dark at stop. Returns the lamps with their colors.
function deskSignal(n, parent) {
  const {x, y} = n, g = svg("g", {class:"desk"}, parent), side = n.left ? -1 : 1, STEP = 9;
  const colors = n.shunting ? ["white"] : n.proceed.shunting ? ["green", "white"] : ["green", "red", "yellow", "white"];
  const wide = (colors.length - 1) * STEP, from = n.left ? x : x - wide, h = y + 16 * side;
  svg("circle", {cx:x, cy:y, r:6.5, class:"mark"}, g);
  svg("rect", {x:from - 5.5, y:h - 5.5, width:wide + 11, height:11, rx:5.5, class:"plate"}, g);
  svg("text", {x:n.left ? from + wide + 9 : from - 9, y:h, class:`name ${n.left ? "after" : "before"}`}, g).textContent = n.name;
  return colors.map((c, i) => [c, svg("circle", {cx:from + i * STEP, cy:h, r:3.6}, g)]);
}
/// Colors that shine on the desk: it tells what is permitted, not the exact aspect
const deskLamps = aspect => !aspect ? [] : aspect === "stop" ? ["red"] : aspect === "shunting" ? ["white"] : aspect === "call_on" ? ["red", "white"]
  : aspect === "clear" ? ["green"] : ["green", "yellow"];
const calm = matchMedia("(prefers-reduced-motion: reduce)");
/// A blade of a switch that has just moved
const showMove = e => { if (!calm.matches && e.animate) e.animate([{opacity:.1}, {opacity:1}], {duration:280, easing:"ease-out"}); };

// --- train routes: click the start signal, then the target track
// `shunts` = only behind a signal, where the train turns and comes back to another track
let routes = [], start = null, shunts = false, routeLayer = null, routeKey = null, heldSections = new Map();
const sameSection = (i, j) => i === j || plan.sections[i].sensor !== null && plan.sections[i].sensor === plan.sections[j].sensor;
const isTarget = i => start !== null && routes.some(r => r.signal === start && r.shunting === shunts && sameSection(r.target, i));

function selectStart(i, shunting = false) { start = i; shunts = shunting; if (state) refresh(); }
async function setRoute(section) { if (await command(`${shunts ? "shunt" : "route"} ${start} ${section}`)) selectStart(null); }
function clickSignal(i) {
  if (start === null) return selectStart(i);
  if (start === i) return selectStart(null);
  // a signal standing on a possible target track means that track
  const n = plan.signals[i];
  const at = plan.sections.reduce((a, u, j) => { const d = distance([n.x, n.y], u); return d < a[0] ? [d, j] : a; }, [12, null])[1];
  if (at !== null && isTarget(at)) setRoute(at); else selectStart(i);
}
/// Bar for the selected signal: what to do next, routes to cancel, manual aspects
function showRouteBar() {
  const bar = $("#routebar"), n = start === null ? null : plan.signals[start];
  bar.hidden = !n || !!editor || !!timetable;
  if (!n) { bar.dataset.key = ""; return; }
  const own = state.routes.filter(l => routes[l.route] && routes[l.route].signal === start);
  const waiting = own.some(l => l.phase !== "passing"), automatic = own.some(l => l.train !== null);
  const key = JSON.stringify([start, shunts, version, own.map(l => [l.id, l.phase]), state.aspects[start]]);
  if (bar.dataset.key === key) return;
  bar.dataset.key = key;
  const button = (textContent, onclick, className = "") => html("button", {textContent, onclick, className});
  const phases = {setting:say("being set", "staví se", "wird eingestellt"), ready:say("set", "postavená", "eingestellt"), passing:say("train passing", "projíždí vlak", "Zug fährt durch"), releasing:say("being released", "uvolňuje se", "wird aufgelöst"), broken:say("disturbed", "narušená", "gestört")};
  const leads = shunting => routes.some(r => r.signal === start && r.shunting === shunting);
  bar.replaceChildren(
    html("b", {textContent:say(`Signal ${n.name}`, `Návěstidlo ${n.name}`, `Signal ${n.name}`)}),
    ...(state.aspects[start] ? [html("span", {className:"aspect"}, lamps(n, state.aspects[start]), aspectName(n, state.aspects[start]))] : []),
    html("span", {textContent:waiting ? "" : shunts ? say("click the section where the train changes direction", "klikněte na úsek, kde vlak změní směr", "klicken Sie auf den Abschnitt, in dem der Zug die Richtung wechselt") : leads(false) ? say("click the destination track", "klikněte na cílovou kolej", "klicken Sie auf das Zielgleis") : say("no route leads from it", "nevede od něj žádná cesta", "von hier führt keine Fahrstraße")}),
    ...own.flatMap(l => [
      html("span", {textContent:`${routes[l.route].shunting ? say("shunting to", "posun na", "Rangieren nach") : say("route to", "cesta na", "Fahrstraße nach")} ${routes[l.route].shunting ? trackName(plan.sections[routes[l.route].target].sensor) : plan.sections[routes[l.route].target].name || say("the destination track", "cílovou kolej", "Zielgleis")}: ${phases[l.phase]}${l.train === null ? "" : `, ${say("automatically", "automaticky", "automatisch")} ${locoName(l.train)}`}`}),
      ...(l.phase === "releasing" || l.train !== null ? [] : [button(say("Cancel the route", "Zrušit cestu", "Fahrstraße auflösen"), async () => { if (await command(`cancel ${l.id}`)) selectStart(null); }, "danger")])]),
    ...(own.length || !leads(true) ? [] : [html("button", {textContent:say("Shunting", "Posun", "Rangieren"), ariaPressed:shunts, onclick:() => selectStart(start, !shunts),
      title:say("The train goes only behind the switches, changes direction and comes back to another track", "Vlak zajede jen za výhybky, změní směr a vrátí se na jinou kolej", "Der Zug fährt nur hinter die Weichen, wechselt die Richtung und kommt auf ein anderes Gleis zurück")})]),
    ...(!automatic ? [allows(state.aspects[start])
      ? button(say("Set to stop", "Dát na stůj", "Auf Halt stellen"), () => command(`signal ${start} 0`))
      : button(waiting ? say("Allow a ride", "Povolit jízdu", "Fahrt erlauben") : say("Allow by hand", "Povolit ručně", "Von Hand erlauben"), () => command(`signal ${start} 1`)),
      ...(own.length ? [] : aspectChoice(n, start))] : []),
    button(say("Close", "Zavřít", "Schließen"), () => selectStart(null)));
}
/// A timetable holds for every ride, so what stands or rides on the layout now would only be
/// confused with its way. A journey starts at once and needs to show it.
const hidesTraffic = () => timetable instanceof Timetable;
/// Draws locked routes over the tracks; occupied sections stay red
function showRoutes(live) {
  const held = live && !editor && !hidesTraffic() ? state.routes.flatMap(l => routes[l.route] ? routes[l.route].parts.flatMap((p, i) =>
    l.released[i] ? [] : [{...p, phase:l.phase, shunt:routes[l.route].shunting || plan.signals[routes[l.route].signal].shunting ? " shunt" : "", red:(state.sensors[plan.sections[p.section].sensor] || [])[0] === true}]) : []) : [];
  const key = JSON.stringify(held.map(p => [p.section, p.phase, p.red, p.lines[0]]));
  if (key !== routeKey) {
    routeKey = key;
    routeLayer.replaceChildren(...held.filter(p => !p.red).map(p => svg("path", {d:linesPath(p.lines), class:p.phase + p.shunt})));
  }
  const locked = {};
  heldSections = new Map(held.map(p => [p.section, (p.phase === "broken" ? " held broken" : " held") + p.shunt]));
  for (const p of held) for (const [address] of p.switches) locked[address] = (p.phase === "broken" ? " locked broken" : " locked") + p.shunt;
  return locked;
}
function renderAll() {
  draw(plan, bounds(plan, 26));
  document.title = `Hradlo – ${plan.name}`;
  for (const a in cards) { cards[a].el.remove(); delete cards[a]; }
  renderTrains();
  renderList();
  renderPanels();
}
async function loadPlan() {
  const o = await (await fetch("/plan")).json();
  plan = o.plan; version = o.version; routes = o.routes; mistakes = o.mistakes;
  if (start >= plan.signals.length) start = null;
  renderAll();
  if (state) refresh();
}
/// Saves the whole plan; returns an error text or null
async function savePlan(p) {
  try {
    const o = await fetch(`/plan/${version}`, {method:"POST", headers:{"X-Hradlo-Panel":"1"}, body:JSON.stringify(p)});
    if (!o.ok) return await o.text();
    await loadPlan();
    return null;
  } catch { return say("the program does not respond", "program neodpovídá", "das Programm antwortet nicht"); }
}
const LAST_FUNCTION = 28;
const NO_FUNCTIONS = Array(9).fill("");
/// F0-F8 and the named ones above them; the others are shown by a button, or when they
/// are on. `make` creates the element of one function, `box` gets them all.
function fillFunctions(box, names, make) {
  const all = Array.from({length:LAST_FUNCTION + 1}, (_, i) => make(i, names[i] ? `F${i} ${names[i]}` : `F${i}`, names[i] || ""));
  const extra = all.filter((_, i) => i > 8 && !names[i]);
  extra.forEach(e => e.classList.add("extra"));
  const more = html("button", {type:"button", className:"more", textContent:"F9–F28", title:say("Show also functions without a name", "Ukázat i funkce bez popisku", "Auch Funktionen ohne Namen zeigen"), onclick:() => more.setAttribute("aria-expanded", box.classList.toggle("all"))});
  more.setAttribute("aria-expanded", false);
  box.append(...all, ...(extra.length ? [more] : []));
  return all;
}
/// Buttons that switch functions of a locomotive
const functionButtons = (box, address, names, className = "") => fillFunctions(box, names, (i, label, title) => html("button", {textContent:label, title, className,
  onclick:e => command(`function ${address} ${i} ${e.currentTarget.getAttribute("aria-pressed") === "true" ? 0 : 1}`)}));
/// Choice of the functions that are on during a ride; `onChange` gets their numbers
function functionChoice(names, chosen, onChange) {
  const box = html("div", {className:"functions"});
  let on = chosen.slice();
  fillFunctions(box, names, (i, label) => html("label", {className:"inline"}, html("input", {type:"checkbox", checked:on.includes(i), onchange:e => {
    on = e.target.checked ? [...on, i].sort((a, b) => a - b) : on.filter(x => x !== i); onChange(on); }}), label));
  return html("div", {}, say("Functions on during the ride", "Za jízdy zapnuté funkce", "Funktionen, die während der Fahrt eingeschaltet sind"), box);
}
const cards = {};
let wanted = null;                                   // the locomotive whose throttle was asked for here
function makeCard(l) {
  const v = plan.locomotives.find(x => x.address === l.address) || {name:say("Locomotive", "Lokomotiva", "Lok"), functions:NO_FUNCTIONS};
  const a = l.address, k = {};
  k.r = html("span"); k.real = html("small");
  const showSpeed = r => { text(k.r, percent(r)); text(k.real, realSpeed(a, r)); };
  k.show = showSpeed;
  k.s = html("input", {type:"range", min:0, max:126, value:l.speed, ariaLabel:`${say("Speed", "Rychlost", "Geschwindigkeit")} ${v.name}`});
  let pending = null, held = false, stopped = false;
  const send = () => { pending = null; command(`speed ${a} ${k.s.value}`); };
  k.s.onpointerdown = () => { held = true; stopped = false; };
  k.s.onpointerup = k.s.onpointercancel = () => held = stopped = false;
  k.s.oninput = () => {
    // Stop came while the slider was held: it counts again after it is released
    if (stopped) { k.s.value = 0; return; }
    dragging[a] = Date.now(); showSpeed(+k.s.value);
    if (!pending) pending = setTimeout(send, 120);
  };
  /// Nothing set before Stop may be sent after it
  k.stop = () => { clearTimeout(pending); pending = null; stopped = held; k.s.value = 0; dragging[a] = 0; showSpeed(0); };
  k.back = html("button", {className:"dir", onclick:() => command(`direction ${a} 0`)}, icon("way", "full reverse"), say("Backward", "Vzad", "Zurück"));
  k.halt = html("button", {textContent:say("Halt", "Stát", "Halt"), className:"halt", onclick:() => { k.s.value = 0; dragging[a] = 0; command(`speed ${a} 0`); }});
  k.forward = html("button", {className:"dir", onclick:() => command(`direction ${a} 1`)}, say("Forward", "Vpřed", "Vorwärts"), icon("way", "full"));
  k.picture = html("img", {className:"loco", alt:"", hidden:true});
  const functions = html("div", {className:"fns"});
  k.f = functionButtons(functions, a, v.functions);
  // those with a name are first and wider
  const named = k.f.filter((_, i) => v.functions[i]);
  named.forEach((b, i) => { b.classList.add("named"); b.classList.toggle("alone", i === named.length - 1 && i % 2 === 0); });
  functions.prepend(...named);
  k.el = html("div", {className:"card"},
    html("div", {className:"head"}, html("b", {textContent:`${a}  ${[v.name, ...coupledNames(a)].join(" + ")}`}),
      html("button", {textContent:say("Edit", "Upravit", "Bearbeiten"), onclick:() => editLoco(a)}),
      html("button", {textContent:say("Release", "Pustit", "Abgeben"), title:say("Stop it and give up control", "Zastavit a přestat řídit", "Anhalten und die Steuerung abgeben"), onclick:() => command(`release ${a}`)})),
    html("div", {className:"body"}, k.picture, html("div", {className:"readout"}, say("Speed", "Rychlost", "Geschwindigkeit"), k.real, k.r), k.s,
      html("div", {className:"row"}, k.back, k.halt, k.forward), functions));
  const all = $("#cards");
  all.append(k.el);
  // the one just asked for is shown, also when there are more of them than fit in
  // and on a small screen the page itself has to move to it
  if (wanted === a) {
    wanted = null; all.scrollLeft = k.el.offsetLeft - all.offsetLeft;
    requestAnimationFrame(() => $(".throttles").scrollIntoView({block:"nearest", behavior:"smooth"}));
  }
  return cards[a] = k;
}
const capital = t => t && t[0].toUpperCase() + t.slice(1);
const percent = r => Math.round(r / 126 * 100) + " %";
const text = (e, t) => { if (e.textContent !== t) e.textContent = t; };
const setPressed = (e, z) => e.setAttribute("aria-pressed", z);

const stationName = () => {
  const name = state.simulator ? "" : plan.command_station_name || state.station;
  return state.simulator ? say("Simulated command station", "Simulovaná centrála", "Simulierte Zentrale") : name ? say(`Command station ${name}`, `Centrála ${name}`, `Zentrale ${name}`) : say("Command station", "Centrála", "Zentrale");
};

/// How many sensors have already told whether their section is occupied. After connecting
/// it stands over a gray plan, which does not know the state of the layout yet; later, and
/// while something is edited, only in a bar.
function showSensors(alive) {
  const {all, silent, asking, starting, powerOff} = state.detectors, bar = $("#sensorBar"), over = $("#loading"), known = all - silent.length;
  const waits = alive && state.connected && silent.length > 0, loading = waits && starting && !editor && !timetable;
  bar.hidden = !waits || loading; over.hidden = !loading;
  $("#plan").classList.toggle("loading", loading);
  if (!waits) return;
  const [head, progress, rest] = ["span", "progress", "small"].map(e => (loading ? over : bar).querySelector(e)), MOST = 12;
  text(head, loading ? say(`${known} of ${all} sensors have reported`, `Ohlásilo se ${known} z ${all} snímačů`, `${known} von ${all} Meldern haben sich gemeldet`)
    : asking ? say(`Reading the sensors: ${known} of ${all} have reported`, `Načítám snímače: ohlásilo se ${known} z ${all}`, `Melder werden gelesen: ${known} von ${all} haben sich gemeldet`)
    : say(`Sensors that have reported so far: ${known} of ${all}`, `Snímače, které se už ohlásily: ${known} z ${all}`, `Melder, die sich bisher gemeldet haben: ${known} von ${all}`));
  progress.max = all; progress.value = known; progress.setAttribute("aria-label", head.textContent);
  const names = silent.slice(0, MOST).join(", ") + (silent.length > MOST ? say(` and others (${silent.length - MOST})`, ` a další (${silent.length - MOST})`, ` und weitere (${silent.length - MOST})`) : "");
  text(rest, powerOff ? say("The track power is off for a moment, so that the sensors report", "Napájení kolejí je na chvíli vypnuté, aby se snímače ohlásily", "Die Gleisspannung ist kurz abgeschaltet, damit sich die Melder melden")
    : asking ? say(`Waiting for ${names}`, `Čekám na ${names}`, `Warten auf ${names}`)
    : say(`No answer from ${names}. Their sections count as occupied until they report`, `Neodpovídají ${names}. Jejich úseky se berou jako obsazené, dokud se neozvou`, `Keine Antwort von ${names}. Ihre Abschnitte gelten als besetzt, bis sie sich melden`));
}

let sectionStates = [];
function refresh() {
  const alive = Date.now() - lastState < 3500 && state;
  const banner = $("#lostBar");
  const error = !alive ? say("The panel has lost its connection to the program. The state on the plan is not valid. If the program is running, the trains stop within 6 s; otherwise use the button on the command station.", "Panel ztratil spojení s programem. Stav na plánku neplatí. Pokud program běží, vlaky do 6 s zastaví; jinak použijte tlačítko na centrále.", "Das Stellpult hat die Verbindung zum Programm verloren. Der Zustand im Gleisplan gilt nicht. Wenn das Programm läuft, halten die Züge innerhalb von 6 s an; sonst benutzen Sie die Taste an der Zentrale.")
    : !state.connected ? `${say("No connection to the command station", "Není spojení s centrálou", "Keine Verbindung zur Zentrale")} ${state.address}${state.error ? ": " + state.error : ""}`
    : state.unresponsive ? say("The command station does not confirm commands, stop the trains by the button on it", "Centrála nepotvrzuje povely, zastavujte tlačítkem na centrále", "Die Zentrale bestätigt keine Befehle, halten Sie die Züge mit der Taste an der Zentrale an") : "";
  text(banner, error); banner.hidden = !error;
  const watches = alive && state.control === "watch";
  $("#watchBar").hidden = !watches;
  const allowed = alive && state.connected && state.control === "own";
  document.querySelectorAll(".ctl,#cards button,#cards input").forEach(e => e.disabled = !allowed);
  if (!state) return;
  $("#simBar").hidden = !state.simulator;
  showSensors(alive);
  text($("#connection"), `${stationName()}, ${state.address}${!alive || !state.connected ? say(", no connection", ", bez spojení", ", keine Verbindung") : `, ${say("messages", "zpráv", "Meldungen")} ${state.received}${state.invalid ? `, ${say("bad", "vadných", "fehlerhaft")} ${state.invalid}` : ""}${state.disconnects ? `, ${say("lost connections", "výpadků spojení", "Verbindungsausfälle")} ${state.disconnects}` : ""}`}`);
  const n = $("#power");
  text(n.lastElementChild, state.power === null ? say("Track power ?", "Napájení ?", "Gleisspannung ?") : state.power ? say("Track power on", "Napájení zapnuto", "Gleisspannung ein") : say("Track power off", "Napájení vypnuto", "Gleisspannung aus"));
  n.firstElementChild.className = "led" + (state.power === null ? "" : state.power ? " green" : " red");
  setPressed(n, state.power === true);
  $("#edit").hidden = !!editor || !!timetable;
  if (state.version !== version && !editor && !timetable && !loading) { loading = true; loadPlan().finally(() => loading = false); return; }
  const locked = showRoutes(alive);
  showRouteBar();
  const hidden = hidesTraffic();
  sectionStates = sectionViews.map(({u}) => {
    const [o, k] = state.sensors[u.sensor] || [null, false];
    return u.sensor === null ? " nosensor" : !alive || o === null ? "" : hidden ? " free" : k ? " flicker" : o ? " occupied" : " free";
  });
  sectionViews.forEach(({u, g, t}, i) => {
    const [o] = state.sensors[u.sensor] || [null];
    const c = "block" + sectionStates[i] + (heldSections.has(i) ? " reserved" : "") + (editor && editor.isSelected(g) ? " selected" : "") + (!editor && isTarget(i) ? " target" : "") + (timetable ? timetable.sectionClass(i) : "");
    if (g.getAttribute("class") !== c) g.setAttribute("class", c);
    text(t, `${sectionTitle(u)}: ${o === null ? say("unknown state", "neznámý stav", "unbekannter Zustand") : o ? say("occupied", "obsazeno", "besetzt") : say("free", "volno", "frei")}`);
  });
  const setClass = (e, c) => { if (e.getAttribute("class") !== c) e.setAttribute("class", c); };
  for (const {e, section} of labelViews) setClass(e, "track" + (sectionStates[section] || "") + (heldSections.get(section) || "") + (editor && editor.isSelected(e) ? " selected" : ""));
  for (const v of switchViews) {
    // until the command station says something, the position from the last time is shown
    const a = v.v.address, known = alive ? state.switches[a] : undefined, p = alive ? known ?? state.lastSwitches[a] : undefined;
    const [o, k] = alive && !hidden && v.where && state.sensors[v.where.sensor] || [];
    setClass(v.g, "switch" + (k ? " flicker" : o ? " occupied" : "") + (locked[a] || "") + (editor && editor.isSelected(v.g) ? " selected" : ""));
    const [active, idle] = v.shapes[p === undefined ? "unknown" : p ? "straight" : "branch"];
    if (v.active.getAttribute("d") !== active) { if (v.active.hasAttribute("d")) showMove(v.active); v.active.setAttribute("d", active); v.idle.setAttribute("d", idle); }
    const name = `${v.v.name || say("Switch", "Výhybka", "Weiche")} (${say("address", "adresa", "Adresse")} ${a}): ${p === undefined ? say("unknown position", "neznámá poloha", "unbekannte Stellung") : p ? say("straight", "přímo", "gerade") : say("diverging", "odbočkou", "abzweigend")}${p !== undefined && known === undefined ? say(", the last known before closing", ", naposledy před vypnutím", ", zuletzt vor dem Beenden") : ""}`;
    text(v.t, name); v.g.setAttribute("aria-label", name);
  }
  for (const v of signalViews) {
    const j = alive ? state.aspects[v.i] : undefined;
    setClass(v.g, "signal" + (v.n.shunting ? " shunting" : "") + (!alive ? " unknown" : allows(j) ? " proceed" : "") + (!editor && start === v.i ? " start" : "") + (editor && editor.isSelected(v.g) ? " selected" : ""));
    const name = `${say("Signal", "Návěstidlo", "Signal")} ${v.n.name}: ${inside(aspectName(v.n, j))}${v.n.stop ? "" : say(" (no address)", " (nemá adresu)", " (keine Adresse)")}`;
    text(v.t, name); v.g.setAttribute("aria-label", name);
    const lit = deskLamps(j);
    for (const [color, e] of v.desk) setClass(e, `lamp ${color}${lit.includes(color) ? " lit" : ""}${j === "call_on" && color === "white" ? " flashing" : ""}`);
  }
  hearChanges(alive);
  refreshTables(alive);
  if (editor) editor.onState();
  refreshTrains(alive);
  refreshList(alive);
  refreshDecoders();
  refreshService();
  refreshGuide();
  refreshClock();
  if (timetable && timetable.onState) timetable.onState();
  // automatic trains are driven by the program
  const own = state.throttles.filter(l => !isAutomatic(l.address) && leaderOf(l.address) === null && !wagonOf(l.address));
  for (const a in cards) if (!own.some(l => l.address == a)) { cards[a].el.remove(); delete cards[a]; }
  for (const l of own) {
    const k = cards[l.address] || makeCard(l);
    if (!(Date.now() - dragging[l.address] < 700)) { k.s.value = l.speed; k.show(l.speed); }
    showPicture(k.picture, l.address);
    setPressed(k.forward, l.forward); setPressed(k.back, !l.forward);
    k.forward.classList.toggle("on", l.forward); k.back.classList.toggle("on", !l.forward);
    k.f.forEach((f, i) => setPressed(f, !!(l.functions >> i & 1)));
    if (!allowed || !l.owned) k.el.querySelectorAll("button,input").forEach(e => e.disabled = true);
  }
  const lastNotice = state.notices.length ? state.notices[state.notices.length - 1][0] : 0;
  if ($("#log").dataset.n != lastNotice) {
    $("#log").dataset.n = lastNotice;
    const last = state.notices[state.notices.length - 1];
    text($("#lastNotice"), last ? `${new Date(last[1]).toLocaleTimeString(LOCALE)}  ${capital(last[2])}` : "");
    $("#log").replaceChildren(...state.notices.slice().reverse().map(h =>
      html("li", {}, html("time", {textContent:new Date(h[1]).toLocaleTimeString(LOCALE)}), capital(h[2]))));
  }
}
// --- messages for the command station, loaded only while they are shown
let trafficKey = null;
function showSide(id) {
  for (const t of ["notices", "traffic"]) {
    $(`#tab-${t}`).setAttribute("aria-selected", t === id);
    $(`#${t}`).hidden = t !== id;
  }
  trafficKey = null;
  refreshTraffic();
}
async function refreshTraffic() {
  // a list scrolled down is being read, so it stays as it is
  if ($("#traffic").hidden || document.hidden || trafficKey && $("#messages").scrollTop > 4) return;
  let list;
  try { list = await (await fetch("/traffic")).json(); } catch { return; }
  const answers = $("#answers").checked, shown = list.filter(z => z[2] || answers);
  // the last one may still grow
  const last = shown[shown.length - 1], key = `${last ? last[0] + last[3] : 0} ${answers}`;
  if (key === trafficKey) return;
  trafficKey = key;
  $("#messages").replaceChildren(...shown.reverse().map(([, ms, sent, bytes, words]) =>
    html("li", {className:sent ? "" : "answer"}, html("time", {textContent:new Date(ms).toLocaleTimeString(LOCALE)}), sent ? "" : "← ", capital(words), html("code", {textContent:bytes}))));
  $("#noMessages").hidden = shown.length > 0;
  $("#noMessages").textContent = say("Nothing has been sent.", "Nic se neposlalo.", "Es wurde nichts gesendet.");
}
/// The notices are one line under the other parts, or a column next to them
function showNotices(open) { sizes[2] = open ? usualNotices() : 0; applySizes(); saveSizes(); }
$("#openNotices").onclick = () => { showNotices(true); showSide("notices"); $("#closeNotices").focus(); };
$("#closeNotices").onclick = () => { showSide("notices"); showNotices(false); $("#openNotices").focus(); };
$("#tab-notices").onclick = () => showSide("notices");
$("#tab-traffic").onclick = () => showSide("traffic");
$("#report").onclick = async () => {
  try {
    const o = await fetch("/command", {method:"POST", headers:{"X-Hradlo-Panel":"1"}, body:"report"}), t = await o.text();
    toast(o.ok ? say(`Saved on the computer with Hradlo: ${t}`, `Uloženo v počítači s Hradlem: ${t}`, `Auf dem Computer mit Hradlo gespeichert: ${t}`) : capital(t));
  } catch { toast(say("The program does not respond.", "Program neodpovídá.", "Das Programm antwortet nicht.")); }
};
$("#answers").onchange = () => { trafficKey = null; refreshTraffic(); };
setInterval(refreshTraffic, 500);

let popup = null;                                    // the open box with choices and its button
function closePopup() {
  if (!popup) return;
  popup.menu.hidden = true; popup.button.setAttribute("aria-expanded", false);
  popup = null;
}
/// At its button, or `top` pixels from the top of the window
function openPopup(menu, button, top) {
  closePopup();
  popup = {menu, button};
  menu.hidden = false; button.setAttribute("aria-expanded", true);
  const b = button.getBoundingClientRect(), under = b.bottom + 4, height = menu.offsetHeight;
  menu.style.top = `${top ?? (under + height <= innerHeight ? under : Math.max(8, b.top - 4 - height))}px`;
  menu.style.left = `${Math.max(8, Math.min(b.left, document.documentElement.clientWidth - menu.offsetWidth - 8))}px`;
}
// under the header, so that it never covers "Stop all trains"
$("#more").onclick = () => popup && popup.menu === $("#moreMenu") ? closePopup() : openPopup($("#moreMenu"), $("#more"), Math.max(0, $("header").getBoundingClientRect().bottom) + 4);
$("#board").onclick = () => openBoard();
for (const m of document.querySelectorAll(".popup")) m.addEventListener("click", e => { if (e.target.closest("button")) closePopup(); });
addEventListener("pointerdown", e => { if (popup && !popup.menu.contains(e.target) && !popup.button.contains(e.target)) closePopup(); }, true);
for (const e of ["resize", "scroll"]) addEventListener(e, closePopup, true);
/// Only in the window of the application: a browser has no start screen
$("#leave").hidden = !window.hasBoard;
$("#leave").onclick = () => {
  const leave = () => window.ipc.postMessage("leave");
  if (editor || timetable) return toast(say("Save or discard the unfinished changes first.", "Nejdřív uložte nebo zahoďte rozdělané úpravy.", "Speichern oder verwerfen Sie zuerst die offenen Änderungen."));
  // always a question: Esc is easily pressed by mistake
  const busy = !!state && (state.throttles.some(t => t.speed > 0) || state.automation.trains.some(t => t.on) || state.routes.length > 0);
  const o = $("#dialog"), close = html("button", {textContent:say("Cancel", "Zrušit", "Abbrechen"), onclick:() => o.close()});
  o.replaceChildren(html("h3", {textContent:say("Back to the start screen?", "Zpět na úvodní obrazovku?", "Zurück zum Startbildschirm?")}),
    html("p", {textContent:busy ? say("All trains will stop, train routes will be cancelled and other devices will lose the panel.", "Všechny vlaky zastaví, jízdní cesty se zruší a ostatním zařízením panel zmizí.", "Alle Züge halten an, die Fahrstraßen werden aufgelöst und andere Geräte verlieren das Stellpult.")
      : say("Hradlo will disconnect from the command station and other devices will lose the panel.", "Hradlo se odpojí od centrály a ostatním zařízením panel zmizí.", "Hradlo trennt die Verbindung zur Zentrale und andere Geräte verlieren das Stellpult.")}),
    html("div", {className:"actions"}, close, html("button", {className:"primary", textContent:busy ? say("Stop the trains and leave", "Zastavit vlaky a odejít", "Züge anhalten und verlassen") : say("Leave", "Odejít", "Verlassen"), onclick:() => { o.close(); leave(); }})));
  o.showModal();
};
function setLook(id) {
  chooseLook(id);
  const look = $("#look").value = document.documentElement.dataset.look;
  if (window.hasBoard) window.ipc.postMessage(`look ${look}`);
}
$("#look").replaceChildren(...LOOKS.map(l => html("option", {value:l.id, textContent:l.name})));
$("#look").onchange = e => setLook(e.target.value);
setLook(document.documentElement.dataset.look);
$("#language").value = LANGUAGE;
$("#language").onchange = e => command(`language ${e.target.value}`);
function stopAll() {
  closeAsk();
  for (const a in cards) cards[a].stop();
  command("stop");
}
$("#stop").onclick = stopAll;
$("#power").onclick = () => command(`power ${state.power ? 0 : 1}`);
$("#add").onclick = () => editLoco(null);
$("#home").onclick = () => command("sim-home");
// Esc goes one step back: first from an open box with choices and from a question, then from a route that is being chosen, then to the start screen
addEventListener("keydown", e => {
  if (e.key !== "Escape" || e.repeat) return;
  if (popup) { const b = popup.button; e.preventDefault(); closePopup(); return b.focus(); }
  if (!askBox.hidden) { e.preventDefault(); return closeAsk(); }
  if (editor || timetable || document.querySelector("dialog[open]")) return;
  e.preventDefault(); // or the same key would close the question at once
  if (start !== null) selectStart(null);
  else if (window.hasBoard) $("#leave").click();
});

// the other scripts have to be loaded first
addEventListener("DOMContentLoaded", async () => {
  await loadPlan();
  let lastAlive = 0;
  const e = new EventSource("/events");
  // "alive" is sent when data arrive, browsers slow down timers of a hidden tab
  e.onmessage = m => {
    state = JSON.parse(m.data); lastState = Date.now();
    // chosen here, or on another device; unfinished work is not thrown away
    if (state.language !== document.documentElement.lang && !editor && !timetable && !document.querySelector("dialog[open]")) return location.reload();
    if (lastState - lastAlive > 1500) { lastAlive = lastState; command("alive", true); }
    refresh();
  };
  // this device may have been signed out, then the page asks for the code
  e.onerror = async () => { try { if ((await fetch("/departures")).status === 401) location.reload(); } catch { /* no connection, the browser tries again */ } };
  setInterval(refresh, 1000);
});
