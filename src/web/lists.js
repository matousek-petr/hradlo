"use strict";
// Tabs next to the list of locomotives: switches, sensors, signals and lights with their
// state and buttons. Lights are only here, the others are on the plan too.

/// Until the command station says something, the state from the last time counts
const outputState = a => state.switches[a] ?? state.lastSwitches[a];
const lastKnown = a => state.switches[a] === undefined ? say(", the last known before closing", ", naposledy před vypnutím", ", zuletzt vor dem Beenden") : "";

function editOnPlan(list, i) {
  $("#edit").click();
  if (editor) editor.select(list, i);
}

/// `rows` makes the rows from the plan. `look` of a row says what it shows now: its lamp,
/// words, the pressed button, and whether the buttons can not be used.
const LISTS = {
  switches:{
    empty:say("There are no switches on the plan.", "Na plánku nejsou žádné výhybky.", "Im Gleisplan sind keine Weichen."),
    rows:() => plan.switches.map((v, i) => ({
      number:v.address, name:v.name || say("Switch", "Výhybka", "Weiche"), edit:() => editOnPlan("switches", i),
      buttons:[[say("Straight", "Přímo", "Gerade"), () => command(`switch ${v.address} 1`)], [say("Diverging", "Odbočkou", "Abzweigend"), () => command(`switch ${v.address} 0`)]],
      look:() => {
        const p = outputState(v.address);
        if (p === undefined) return {words:say("unknown position", "neznámá poloha", "unbekannte Stellung")};
        const locked = state.routes.some(l => routes[l.route] && routes[l.route].parts.some((part, k) => !l.released[k] && part.switches.some(s => s[0] === v.address)));
        return {words:(p ? say("straight", "přímo", "gerade") : say("diverging", "odbočkou", "abzweigend")) + lastKnown(v.address) + (locked ? say(", locked by a route", ", zamčená jízdní cestou", ", durch eine Fahrstraße verschlossen") : ""), pressed:p ? 0 : 1, held:locked};
      }}))},
  sensors:{
    empty:say("There are no sensors on the plan.", "Na plánku nejsou žádné snímače.", "Im Gleisplan sind keine Melder."),
    rows:() => [...new Set(plan.sections.map(u => u.sensor).filter(Boolean))].map(number => ({
      number, name:plan.sections.filter(u => u.sensor === number).map(u => u.name || say("Section", "Úsek", "Abschnitt")).join(", "), buttons:[],
      edit:() => editOnPlan("sections", plan.sections.findIndex(u => u.sensor === number)),
      look:() => {
        const delay = Math.max(...plan.sections.filter(u => u.sensor === number).map(u => u.free_delay || 0)).toLocaleString(LOCALE);
        const [occupied, flickers, changes, losses] = state.sensors[number] || [null, false, 0, 0];
        const words = occupied === null ? say("unknown state", "neznámý stav", "unbekannter Zustand") : occupied ? say("occupied", "obsazeno", "besetzt") : say("free", "volno", "frei");
        return {lamp:flickers ? "warn" : occupied ? "red" : "", words:words + (flickers ? say(", flickers", ", kmitá", ", flackert") : ""),
          more:[changes || losses ? say(`changes: ${changes}, short losses of contact: ${losses}`, `změny: ${changes}, krátké výpadky: ${losses}`, `Änderungen: ${changes}, kurze Kontaktverluste: ${losses}`) : "",
            delay !== "0" ? say(`free after ${delay} s`, `volno po ${delay} s`, `frei nach ${delay} s`) : ""].filter(Boolean).join(", ")};
      }}))},
  signals:{
    empty:say("There are no signals on the plan.", "Na plánku nejsou žádná návěstidla.", "Im Gleisplan sind keine Signale."),
    rows:() => plan.signals.map((n, i) => ({
      number:n.stop ? n.stop[0] : "", name:n.name, edit:() => editOnPlan("signals", i),
      buttons:[[say("Stop", "Stůj", "Halt"), () => command(`signal ${i} 0`)], [say("Allow a ride", "Povolit jízdu", "Fahrt erlauben"), () => command(`signal ${i} 1`)]], choice:aspectChoice(n, i),
      look:() => {
        const aspect = state.aspects[i], own = state.routes.filter(l => routes[l.route] && routes[l.route].signal === i);
        return {lamps:lamps(n, aspect), words:aspectName(n, aspect), more:n.stop ? "" : say("only on the plan, no address", "jen na plánku, nemá adresu", "nur im Gleisplan, keine Adresse"), pressed:aspect === undefined ? null : allows(aspect) ? 1 : 0, held:own.some(l => l.train !== null)};
      }}))},
  lights:{
    empty:say("There are no lights. \"Add\" makes one from an output of an accessory module.", "Žádná světla tu nejsou. „Přidat“ založí světlo na výstupu modulu příslušenství.", "Es gibt keine Lichter. „Hinzufügen“ macht eines aus einem Ausgang eines Zubehörmoduls."),
    rows:() => plan.lights.map(l => ({
      number:l.address, name:l.name, edit:() => editLight(l.address),
      buttons:[[say("Off", "Vypnout", "Aus"), () => command(`light ${l.address} 0`)], [say("On", "Zapnout", "Ein"), () => command(`light ${l.address} 1`)]],
      look:() => {
        const on = outputState(l.address);
        const more = l.on === undefined ? "" : say(`by model time ${clockText(l.on)}–${clockText(l.off)}`, `podle času ${clockText(l.on)}–${clockText(l.off)}`, `nach Modellzeit ${clockText(l.on)}–${clockText(l.off)}`);
        if (on === undefined) return {words:say("unknown state", "neznámý stav", "unbekannter Zustand"), more};
        return {more, lamp:on ? "lit" : "", words:(on ? say("on", "svítí", "ein") : say("off", "nesvítí", "aus")) + lastKnown(l.address), pressed:on ? 1 : 0};
      }}))}};

let shownList = "trains", listRows = [];
function showList(id) {
  shownList = id;
  for (const t of document.querySelectorAll(".locos [role=tab]")) t.setAttribute("aria-selected", t.id === `tab-${id}`);
  $("#trains").hidden = id !== "trains"; $("#list").hidden = id === "trains";
  $("#list").setAttribute("aria-labelledby", `tab-${id}`);
  $(".locos").classList.toggle("others", id !== "trains"); $("#addLight").hidden = id !== "lights"; $("#addRule").hidden = id !== "rules";
  $("#list").scrollTop = 0;
  renderList();
  if (id !== "trains" && !calm.matches) $("#list").animate([{opacity:0}, {opacity:1}], {duration:160, easing:"ease-out"});
  if (state) refresh();
}
function renderList() {
  const list = LISTS[shownList];
  listRows = [];
  if (!list) return;
  // signals are found by their names, the others by numbers
  const order = shownList === "signals" ? (a, b) => a.name.localeCompare(b.name, LOCALE, {numeric:true}) : (a, b) => a.number - b.number;
  listRows = list.rows().sort(order).map(r => {
    r.lamp = html("td"); r.text = html("span"); r.more = html("span", {className:"quiet"});
    r.controls = r.buttons.map(([textContent, onclick]) => html("button", {type:"button", className:"ctl", textContent, onclick}));
    (r.choice || []).forEach(e => e.classList.add("ctl"));
    r.tr = html("tr", {ondblclick:e => { if (!e.target.closest("button,select")) r.edit(); }}, r.lamp, html("td", {className:"num", textContent:r.shown ?? r.number}),
      html("td", {className:"name"}, html("b", {textContent:r.name})), html("td", {className:"what"}, r.text, " ", r.more),
      html("td", {}, html("div", {className:"buttons"}, ...(r.choice || []), ...r.controls, html("button", {type:"button", textContent:say("Edit", "Upravit", "Bearbeiten"), onclick:r.edit}))));
    return r;
  });
  $("#listRows").replaceChildren(...(listRows.length ? listRows.map(r => r.tr) : [html("tr", {}, html("td", {colSpan:5, className:"quiet", textContent:list.empty}))]));
}
function refreshList(alive) {
  for (const r of listRows) {
    const l = alive ? r.look() : {words:say("unknown state", "neznámý stav", "unbekannter Zustand")}, key = JSON.stringify([l.lamp, l.words, l.more]);
    if (r.key !== key) {
      r.key = key;
      r.lamp.replaceChildren(l.lamps || (l.lamp === undefined ? "" : html("span", {className:`led ${l.lamp}`})));
      r.text.textContent = l.words; r.more.textContent = l.more || "";
    }
    r.controls.forEach((b, i) => { setPressed(b, l.pressed === i); if (l.held) b.disabled = true; });
    if (l.held) (r.choice || []).forEach(e => e.disabled = true);
  }
}

/// Adds (address null) or edits a light
function editLight(address) {
  const v = plan.lights.find(l => l.address === address), o = $("#dialog");
  const [nameLabel, name] = field(say("Name", "Název", "Name"), v ? v.name : "", null, {maxLength:60, required:true});
  const [addressLabel, addr] = field(say("Address of the output (as of a switch)", "Adresa výstupu (jako u výhybky)", "Adresse des Ausgangs (wie bei einer Weiche)"), v ? address : freeAddress(plan, plan.lights.length ? plan.lights : plan.switches), null, {type:"number", min:1, max:2048, required:true});
  const inverted = html("input", {type:"checkbox", checked:!!v && v.inverted}), error = html("p", {className:"error"});
  const timed = html("input", {type:"checkbox", checked:!!v && v.on !== undefined, onchange:() => showTimes()});
  const [onLabel, on] = field(say("Turn on at", "Rozsvítit v", "Einschalten um"), clockValue(timed.checked ? v.on : 18 * 60), null, {type:"time"});
  const [offLabel, off] = field(say("Turn off at", "Zhasnout v", "Ausschalten um"), clockValue(timed.checked ? v.off : 6 * 60), null, {type:"time"});
  const showTimes = () => { onLabel.hidden = offLabel.hidden = !timed.checked; on.required = off.required = timed.checked; };
  showTimes();
  const save = async onChange => {
    const p = JSON.parse(JSON.stringify(plan));
    onChange(p);
    const e = await savePlan(p);
    if (e) error.textContent = say("Not saved: ", "Neuloženo: ", "Nicht gespeichert: ") + e; else o.close();
  };
  o.replaceChildren(html("form", {onsubmit:e => {
    e.preventDefault();
    const n = {address:+addr.value, name:name.value.trim(), inverted:inverted.checked};
    if (timed.checked) { n.on = clockMinute(on.value); n.off = clockMinute(off.value); }
    save(p => { const i = p.lights.findIndex(l => l.address === address); if (i < 0) p.lights.push(n); else p.lights[i] = n; });
  }}, html("h3", {textContent:v ? say(`Edit: ${v.name}`, `Upravit: ${v.name}`, `Bearbeiten: ${v.name}`) : say("New light", "Nové světlo", "Neues Licht")}), nameLabel, addressLabel,
    html("label", {className:"inline"}, inverted, say("Wired the other way round (On turns it off)", "Obráceně zapojené (Zapnout ho zhasne)", "Umgekehrt verdrahtet (Ein schaltet aus)")),
    html("label", {className:"inline"}, timed, say("By model time", "Podle modelového času", "Nach Modellzeit")), onLabel, offLabel,
    html("div", {className:"actions"}, error,
      ...(v ? [html("button", {type:"button", className:"danger", textContent:say("Delete", "Smazat", "Löschen"), onclick:() => save(p => { p.lights = p.lights.filter(l => l.address !== address); })})] : []),
      html("button", {type:"button", textContent:say("Cancel", "Zrušit", "Abbrechen"), onclick:() => o.close()}),
      html("button", {className:"primary", textContent:say("Save", "Uložit", "Speichern")}))));
  o.showModal();
}
for (const t of ["trains", ...Object.keys(LISTS)]) $(`#tab-${t}`).onclick = () => showList(t);
$("#addLight").onclick = () => editLight(null);
