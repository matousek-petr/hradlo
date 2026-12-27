"use strict";
// Turntables and traversers: on the plan, in the list of switches and in the editor.

const POSITIONS = [[true, say("straight", "přímo", "gerade")], [false, say("diverging", "odbočkou", "abzweigend")]];
const EDGE = 12;                                     // how far from the edge of the table a track may end
const isTraverser = t => t.travel !== undefined;
/// Does a track that ends here end at the table?
function atEdge(t, [x, y]) {
  const reach = Math.min(EDGE, t.radius * .2), dx = Math.abs(x - t.x), dy = Math.abs(y - t.y);
  return isTraverser(t) ? Math.abs(dx - t.radius) <= reach && dy <= t.travel + reach : Math.abs(Math.hypot(dx, dy) - t.radius) <= reach;
}
/// Ends of tracks at the table: point and section
const trackEnds = (p, t) => p.sections.flatMap(u => u.lines.flatMap(c => [c[0], c[c.length - 1]]).filter(k => atEdge(t, k)).map(k => ({k, u})));
const isPort = (p, [x, y]) => (p.turntables || []).some(t => t.tracks.some(k => Math.hypot(k.x - x, k.y - y) <= 3));

/// Gives a record to every track that ends at the table. One that has moved keeps its command.
function fitTracks(p, t) {
  const near = (e, k) => Math.hypot(e.k[0] - k.x, e.k[1] - k.y), ends = trackEnds(p, t);
  const known = new Set(ends.filter(e => t.tracks.some(k => near(e, k) <= 3)));
  let free = ends.filter(e => !known.has(e));
  for (const k of t.tracks.filter(k => !ends.some(e => near(e, k) <= 3))) {
    const e = free.reduce((a, e) => !a || near(e, k) < near(a, k) ? e : a, null);
    if (!e) break;
    [k.x, k.y] = e.k; free = free.filter(o => o !== e);
  }
  for (const {k, u} of free) {
    const used = new Set(t.tracks.map(k => k.name)), base = u.name || say("Track", "Kolej", "Gleis");
    let name = base;
    for (let i = 2; used.has(name); i++) name = `${base} ${i}`;
    t.tracks.push({name, x:k[0], y:k[1], command:[freeAddress(p, t.tracks.length ? t.tracks.map(k => ({address:k.command[0]})) : p.switches), true]});
  }
}

// --- on the plan
let tableViews = [];
/// Can the bridge come to the track by its other end from where it stands now?
const canTurn = (t, i, now) => !!t.tracks[i].other_end || !!t.half_turn && !!now && now[0] === i && !now[1];
/// A click brings the marked end of the bridge to the track, the next one the other end
function moveBridge(i, track) {
  const t = plan.turntables[i], now = state.turntables[i];
  command(`turntable ${i} ${track} ${now && now[0] === track && !now[1] && canTurn(t, track, now) ? 1 : 0}`);
}
function drawTables(p, s) {
  tableViews = (p.turntables || []).map((t, i) => {
    const g = svg("g", {class:"turntable", "data-list":"turntables", "data-i":i}, s), r = t.radius, title = svg("title", {}, g);
    if (isTraverser(t)) svg("rect", {class:"pit", x:t.x - r, y:t.y - t.travel - 10, width:2 * r, height:2 * t.travel + 20}, g);
    else svg("circle", {class:"pit", cx:t.x, cy:t.y, r}, g);
    const bridge = svg("g", {class:"bridge"}, g);
    svg("path", {d:`M${-r + 3} 0H${r - 3}`}, bridge);
    if (!isTraverser(t)) svg("path", {class:"end", d:`M${r - 14} -5V5H${r - 5}V-5Z`}, bridge);
    const ports = t.tracks.map((k, n) => {
      const e = svg("g", {class:"port", tabindex:0, role:"button"}, g), name = svg("title", {}, e);
      svg("circle", {class:"touch", cx:k.x, cy:k.y, r:12}, e);
      const click = () => editor || moveBridge(i, n);
      e.onclick = click; e.onkeydown = onKey(click);
      name.textContent = `${t.name}: ${k.name}`; e.setAttribute("aria-label", name.textContent);
      return e;
    });
    return {t, g, title, bridge, ports};
  });
}
const bridgeText = (t, b) => !b ? say("unknown position", "neznámá poloha", "unbekannte Stellung")
  : (b[2] ? say("moving to ", "přejíždí k ", "fährt zu ") : say("at ", "stojí u ", "steht an ")) + t.tracks[b[0]].name + (b[1] ? say(", other end", ", druhým koncem", ", anderes Ende") : "");
function refreshTables(alive) {
  tableViews.forEach(({t, g, title, bridge}, i) => {
    // an unsaved table has no state yet
    const same = plan.turntables && plan.turntables[i] && plan.turntables[i].name === t.name, b = alive && same ? state.turntables[i] : null, k = b && t.tracks[b[0]];
    const [o, flickers] = alive && state.sensors[t.sensor] || [];
    const look = "turntable" + (!k ? " unknown" : b[2] ? " moving" : "") + (flickers ? " flicker" : o ? " occupied" : "") + (editor && editor.isSelected(g) ? " selected" : "");
    if (g.getAttribute("class") !== look) g.setAttribute("class", look);
    const angle = k && !isTraverser(t) ? Math.atan2(k.y - t.y, k.x - t.x) * 180 / Math.PI + (b[1] ? 180 : 0) : 0;
    const at = `translate(${t.x} ${k && isTraverser(t) ? k.y : t.y}) rotate(${angle})`;
    if (bridge.getAttribute("transform") !== at) bridge.setAttribute("transform", at);
    text(title, `${t.name}: ${k ? bridgeText(t, b) : bridgeText(t, null)}`);
  });
}

// --- in the list of switches
const switchRows = LISTS.switches.rows;
LISTS.switches.rows = () => [...switchRows(), ...(plan.turntables || []).map((t, i) => {
  const choice = html("select", {ariaLabel:`${t.name}: ${say("track", "kolej", "Gleis")}`, onchange:() => { if (choice.value) command(`turntable ${i} ${choice.value} 0`); choice.value = ""; }},
    html("option", {value:"", textContent:say("Go to…", "Přejet k…", "Fahren zu…")}), ...t.tracks.map((k, n) => html("option", {value:n, textContent:k.name})));
  return {number:1e5 + i, shown:"", name:t.name, edit:() => editOnPlan("turntables", i), choice:[choice],
    buttons:isTraverser(t) ? [] : [[say("Turn round", "Otočit o 180°", "Um 180° drehen"), () => {
      const now = state.turntables[i];
      if (!now) return toast(say("Choose a track first.", "Nejdřív vyberte kolej.", "Wählen Sie zuerst ein Gleis."));
      command(`turntable ${i} ${now[0]} ${now[1] ? 0 : 1}`);
    }]],
    look:() => {
      const b = state.turntables[i], o = t.sensor && (state.sensors[t.sensor] || [])[0];
      return {words:bridgeText(t, b), more:o ? say("a train is on it", "stojí na ní vlak", "ein Zug steht darauf") : ""};
    }};
})];

// --- in the editor
/// Fields of an address and a position of one command. `change` gets the new one or null.
function commandFields(c, name, change, reject, optional) {
  const address = html("input", {value:c ? c[0] : "", inputMode:"numeric", autocomplete:"off", ariaLabel:`${name}: ${say("address", "adresa", "Adresse")}`});
  const position = html("select", {disabled:!c, ariaLabel:`${name}: ${say("position", "poloha", "Stellung")}`}, ...POSITIONS.map(([p, textContent]) => html("option", {textContent, selected:!!c && c[1] === p})));
  address.onchange = () => {
    const t = address.value.trim();
    if (!t && optional) return change(null);
    if (!/^\d+$/.test(t) || +t < 1 || +t > 2048) return reject(say("The address is 1 to 2048.", "Adresa je 1 až 2048.", "Die Adresse ist 1 bis 2048."));
    change([+t, c ? c[1] : true]);
  };
  position.onchange = () => change([c[0], POSITIONS[position.selectedIndex][0]]);
  return [address, position];
}
function tableProperties(ed, t, {heading, input, checkbox, reject, toNumber, add, deleteButton}) {
  const change = f => ed.change(p => { f(); fitTracks(p, t); });
  heading(isTraverser(t) ? say("Traverser", "Přesuvna", "Schiebebühne") : say("Turntable", "Točna", "Drehscheibe"));
  input(say("Name", "Název", "Name"), t.name, v => ed.change(() => t.name = v), {maxLength:60});
  checkbox(say("Traverser (it moves sideways and does not turn)", "Přesuvna (jezdí do strany a neotáčí se)", "Schiebebühne (sie fährt seitwärts und dreht sich nicht)"), isTraverser(t), x => {
    if (x) { t.travel = t.radius; delete t.half_turn; t.tracks.forEach(k => delete k.other_end); } else delete t.travel;
    fitTracks(ed.p, t);
  });
  const size = (name, key) => input(name, t[key], v => {
    const n = toNumber(v, 1000);
    if (n === null || n < 20) return reject(say("The size is 20 to 1000.", "Velikost je 20 až 1000.", "Die Größe ist 20 bis 1000."));
    change(() => t[key] = n);
  }, {inputMode:"numeric"});
  size(say("Half of the length of the bridge on the plan", "Polovina délky mostu na plánku", "Halbe Länge der Brücke im Gleisplan"), "radius");
  if (isTraverser(t)) size(say("How far it goes from the middle on the plan", "Kam dojede od středu na plánku", "Weg von der Mitte im Gleisplan"), "travel");
  input(say("Occupancy sensor of the bridge", "Snímač obsazení mostu", "Belegtmelder der Brücke"), t.sensor, v => {
    const n = toNumber(v, 4096);
    if (v && n === null) return reject(say("A sensor number is 1 to 4096.", "Číslo snímače je 1 až 4096.", "Eine Meldernummer ist 1 bis 4096."));
    ed.change(() => { if (n) t.sensor = n; else delete t.sensor; });
  }, {inputMode:"numeric"});
  input(isTraverser(t) ? say("Longest time of a move (s)", "Nejdelší doba jízdy (s)", "Längste Fahrzeit (s)") : say("Longest time of a turn (s)", "Nejdelší doba otáčení (s)", "Längste Drehzeit (s)"), t.time.toLocaleString(LOCALE), v => {
    const n = +v.replace(",", ".");
    if (!(n >= 1 && n <= 300)) return reject(say("The time is 1 to 300 s.", "Doba je 1 až 300 s.", "Die Zeit ist 1 bis 300 s."));
    ed.change(() => t.time = n);
  }, {inputMode:"decimal"});
  const set = (o, key) => c => ed.change(() => { if (c) o[key] = c; else delete o[key]; });
  if (!isTraverser(t)) {
    const name = say("Command for half a turn", "Povel pro otočení o 180°", "Befehl für eine halbe Drehung");
    add(html("label", {}, name), html("div", {className:"command"}, ...commandFields(t.half_turn, name, set(t, "half_turn"), reject, true)));
  }
  add(html("h4", {textContent:say("Tracks and their commands", "Koleje a jejich povely", "Gleise und ihre Befehle")}));
  if (!t.tracks.length) add(html("p", {textContent:say("Draw the tracks up to the edge of the table, they appear here.", "Dokreslete koleje až k okraji točny, objeví se tady.", "Zeichnen Sie die Gleise bis zum Rand der Drehscheibe, sie erscheinen hier.")}));
  const other = say("other end", "druhý konec", "anderes Ende");
  t.tracks.forEach((k, i) => {
    const [label, name] = field(trackEnds(ed.p, t).some(e => Math.hypot(e.k[0] - k.x, e.k[1] - k.y) <= 3) ? say("Track", "Kolej", "Gleis") : say("No track ends here", "Nekončí tu žádná kolej", "Hier endet kein Gleis"), k.name, v => ed.change(() => k.name = v), {maxLength:60});
    add(html("div", {className:"port"}, label, iconButton("close", say("Remove", "Odebrat", "Entfernen"), () => ed.change(() => t.tracks.splice(i, 1)), {ariaLabel:`${say("Remove", "Odebrat", "Entfernen")}: ${k.name}`})),
      html("div", {className:"command"}, ...commandFields(k.command, k.name, set(k, "command"), reject)),
      ...(isTraverser(t) || t.half_turn ? [] : [html("div", {className:"command"}, html("span", {textContent:other}), ...commandFields(k.other_end, `${k.name}, ${other}`, set(k, "other_end"), reject, true))]));
  });
  add(html("button", {type:"button", textContent:say("Find the tracks again", "Najít koleje znovu", "Gleise neu suchen"), onclick:() => change(() => {})}));
  if (!t.sensor) add(html("p", {textContent:say("Without a sensor on the bridge Hradlo asks before every move from an occupied track.", "Bez snímače na mostě se Hradlo zeptá před každým odjezdem mostu od obsazené koleje.", "Ohne Melder auf der Brücke fragt Hradlo vor jeder Fahrt der Brücke von einem besetzten Gleis.")}));
  deleteButton();
}
