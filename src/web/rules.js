"use strict";
// The tab with the rules of the user and the form for one of them. What a rule does is
// carried out by the program, see controller/rules.rs.

const switchLabel = a => { const v = plan.switches.find(v => v.address === a); return v && v.name || say(`switch ${a}`, `výhybka ${a}`, `Weiche ${a}`); };
const lightLabel = a => (plan.lights.find(l => l.address === a) || {name:say(`light ${a}`, `světlo ${a}`, `Licht ${a}`)}).name;
const functionLabel = (address, n) => { const l = vehicle(address); return l && l.functions[n] ? `F${n} ${l.functions[n]}` : `F${n}`; };
const positionLabel = p => p ? say("straight", "přímo", "gerade") : say("diverging", "odbočkou", "abzweigend");

/// When the rule starts, in words
function causeText({when, train, from, to}) {
  const who = train === undefined ? say("a train", "vlak", "ein Zug") : locoName(train), k = when.kind;
  const what = k === "occupied" ? say(`${who} enters ${trackName(when.sensor)}`, `${who} vjede do ${trackName(when.sensor)}`, `${who} fährt in ${trackName(when.sensor)} ein`)
    : k === "free" ? say(`${who} leaves ${trackName(when.sensor)}`, `${who} opustí ${trackName(when.sensor)}`, `${who} verlässt ${trackName(when.sensor)}`)
    : k === "switch" ? `${switchLabel(when.address)}: ${positionLabel(when.straight)}`
    : k === "time" ? say(`at ${clockText(when.minute)} of model time`, `v ${clockText(when.minute)} modelového času`, `um ${clockText(when.minute)} Modellzeit`)
    : say("by the button", "tlačítkem", "mit der Schaltfläche");
  return what + (from === undefined ? "" : say(`, only ${clockText(from)}–${clockText(to)}`, `, jen ${clockText(from)}–${clockText(to)}`, `, nur ${clockText(from)}–${clockText(to)}`));
}
function stepText(s) {
  const on = s.on ? say("on", "zapnout", "ein") : say("off", "vypnout", "aus");
  return s.kind === "light" ? `${lightLabel(s.address)}: ${on}`
    : s.kind === "switch" ? `${switchLabel(s.address)}: ${positionLabel(s.straight)}`
    : s.kind === "function" ? `${s.address === undefined ? "" : locoName(s.address) + " "}${functionLabel(s.address, s.function)}: ${on}`
    : s.kind === "wait" ? `${s.seconds.toLocaleString(LOCALE)} s`
    : say(`"${s.text}"`, `„${s.text}“`, `„${s.text}“`);
}

/// Changes the rules in a copy of the plan; returns an error or null
function saveRules(change) {
  const p = copy(plan);
  p.rules ||= [];
  change(p.rules);
  return savePlan(p);
}
LISTS.rules = {
  empty:say("There are no rules. \"Add\" makes one, such as a light that turns on when a train comes.", "Žádná pravidla tu nejsou. „Přidat“ založí třeba světlo, které se rozsvítí, když přijede vlak.", "Es gibt keine Regeln. „Hinzufügen“ macht eine, etwa ein Licht, das angeht, wenn ein Zug kommt."),
  rows:() => (plan.rules || []).map((r, i) => ({
    number:i, shown:"", name:r.name, edit:() => editRule(i),
    buttons:[[say("Run", "Spustit", "Ausführen"), () => command(`rule ${i}`)],
      [r.off ? say("Turn on", "Zapnout", "Einschalten") : say("Turn off", "Vypnout", "Ausschalten"), async () => {
        const e = await saveRules(all => { if (r.off) delete all[i].off; else all[i].off = true; });
        if (e) toast(say("Not saved: ", "Neuloženo: ", "Nicht gespeichert: ") + e);
      }]],
    look:() => {
      const runs = state.rules.includes(i);
      return {lamp:runs ? "green" : "", words:capital(causeText(r)) + (r.off ? say(", turned off", ", vypnuté", ", ausgeschaltet") : ""), more:r.steps.map(stepText).join(" → ")};
    }}))};

/// Adds (null) or edits a rule
function editRule(index) {
  const known = index === null ? null : plan.rules[index], o = $("#dialog");
  const sensors = LISTS.sensors.rows().sort((a, b) => a.name.localeCompare(b.name, LOCALE, {numeric:true}));
  const r = known ? copy(known) : {name:"", when:{kind:sensors.length ? "occupied" : "button", ...(sensors.length ? {sensor:sensors[0].number} : {})}, steps:[]};
  const error = html("p", {className:"error"}), form = html("form", {className:"rule"});
  const select = (all, value, onChange, ariaLabel = "") => {
    const e = html("select", {ariaLabel, onchange:() => onChange(all[e.selectedIndex][0])}, ...all.map(([v, textContent]) => html("option", {textContent, selected:v === value})));
    return e;
  };
  const label = (name, ...e) => html("label", {}, name, ...e);
  const byName = list => list.map(v => [v.address, v.name || String(v.address)]).sort((a, b) => a[1].localeCompare(b[1], LOCALE, {numeric:true}));
  const switches = byName(plan.switches), lights = byName(plan.lights), locos = byName([...plan.locomotives, ...(plan.wagons || [])]);
  const positions = [[true, positionLabel(true)], [false, positionLabel(false)]], onOff = [[true, say("on", "zapnout", "ein")], [false, say("off", "vypnout", "aus")]];

  const causes = [["button", say("Only by the button", "Jen tlačítkem", "Nur mit der Schaltfläche")],
    ...(sensors.length ? [["occupied", say("A train enters a section", "Vlak vjede do úseku", "Ein Zug fährt in einen Abschnitt ein")], ["free", say("A train leaves a section", "Vlak opustí úsek", "Ein Zug verlässt einen Abschnitt")]] : []),
    ...(switches.length ? [["switch", say("A switch is moved", "Přestaví se výhybka", "Eine Weiche wird gestellt")]] : []),
    ["time", say("Model time", "Modelový čas", "Modellzeit")]];
  const newCause = kind => kind === "switch" ? {kind, address:switches[0][0], straight:true} : kind === "time" ? {kind, minute:18 * 60}
    : kind === "button" ? {kind} : {kind, sensor:r.when.sensor ?? sensors[0].number};
  const kinds = [...(lights.length ? [["light", say("Light", "Světlo", "Licht")]] : []), ...(switches.length ? [["switch", say("Switch", "Výhybka", "Weiche")]] : []),
    ["function", say("Function of a vehicle", "Funkce vozidla", "Funktion eines Fahrzeugs")], ["wait", say("Pause", "Pauza", "Pause")], ["notice", say("Notice", "Hlášení", "Meldung")]];
  const newStep = kind => kind === "light" ? {kind, address:lights[0][0], on:true} : kind === "switch" ? {kind, address:switches[0][0], straight:true}
    : kind === "function" ? {kind, ...(ofSection() || !locos.length ? {} : {address:locos[0][0]}), function:0, on:true} : kind === "wait" ? {kind, seconds:2} : {kind, text:""};
  const ofSection = () => r.when.kind === "occupied" || r.when.kind === "free";

  const number = (value, attrs, onChange) => html("input", {type:"number", value, required:true, ...attrs, onchange:e => onChange(+e.target.value)});
  const controls = s => s.kind === "light" ? [select(lights, s.address, v => s.address = v), select(onOff, s.on, v => s.on = v)]
    : s.kind === "switch" ? [select(switches, s.address, v => s.address = v), select(positions, s.straight, v => s.straight = v)]
    : s.kind === "function" ? [select([...(ofSection() || s.address === undefined ? [[undefined, say("the train that started it", "vlak, který ho spustil", "der auslösende Zug")]] : []), ...locos], s.address, v => { s.address = v; if (v === undefined) delete s.address; draw(); }),
      select(Array.from({length:LAST_FUNCTION + 1}, (_, i) => [i, functionLabel(s.address, i)]), s.function, v => s.function = v), select(onOff, s.on, v => s.on = v)]
    : s.kind === "wait" ? [number(s.seconds, {min:.1, max:3600, step:.1, ariaLabel:say("Seconds", "Sekundy", "Sekunden")}, v => s.seconds = v), html("span", {textContent:"s"})]
    : [html("input", {value:s.text, maxLength:60, required:true, autocomplete:"off", ariaLabel:say("Text of the notice", "Text hlášení", "Text der Meldung"), onchange:e => s.text = e.target.value.trim()})];
  const time = (name, key) => html("input", {type:"time", required:true, ariaLabel:name, value:clockValue(r[key]), onchange:e => r[key] = clockMinute(e.target.value)});
  const save = async change => { const e = await saveRules(change); if (e) error.textContent = say("Not saved: ", "Neuloženo: ", "Nicht gespeichert: ") + e; else o.close(); };

  const draw = () => {
    const w = r.when, add = html("select", {ariaLabel:say("Add a step", "Přidat krok", "Schritt hinzufügen"), onchange:() => { r.steps.push(newStep(kinds[add.selectedIndex - 1][0])); draw(); }},
      html("option", {textContent:say("Add a step…", "Přidat krok…", "Schritt hinzufügen…"), selected:true}), ...kinds.map(([, textContent]) => html("option", {textContent})));
    form.replaceChildren(html("h3", {textContent:known ? say(`Edit: ${known.name}`, `Upravit: ${known.name}`, `Bearbeiten: ${known.name}`) : say("New rule", "Nové pravidlo", "Neue Regel")}),
      label(say("Name", "Název", "Name"), html("input", {value:r.name, maxLength:60, required:true, autocomplete:"off", onchange:e => r.name = e.target.value.trim()})),
      label(say("When", "Kdy", "Wann"), select(causes, w.kind, kind => { r.when = newCause(kind); if (!ofSection()) delete r.train; draw(); })),
      ...(ofSection() ? [label(say("Section", "Úsek", "Abschnitt"), select(sensors.map(u => [u.number, `${u.name} (${u.number})`]), w.sensor, v => w.sensor = v)),
        label(say("Train", "Vlak", "Zug"), select([[undefined, say("any", "kterýkoli", "beliebig")], ...locos], r.train, v => { r.train = v; if (v === undefined) delete r.train; draw(); })),
        ...(r.train === undefined ? [] : [html("p", {textContent:say("Hradlo recognizes only trains that it drives by itself.", "Hradlo pozná jen vlaky, které samo řídí.", "Hradlo erkennt nur Züge, die es selbst fährt.")})])]
        : w.kind === "switch" ? [label(say("Switch", "Výhybka", "Weiche"), select(switches, w.address, v => w.address = v)), label(say("Moved to", "Poloha", "Stellung"), select(positions, w.straight, v => w.straight = v))]
        : w.kind === "time" ? [label(say("Time", "Čas", "Zeit"), html("input", {type:"time", required:true, value:clockValue(w.minute), onchange:e => w.minute = clockMinute(e.target.value)}))] : []),
      ...(w.kind === "button" || w.kind === "time" ? [] : [html("label", {className:"inline"}, html("input", {type:"checkbox", checked:r.from !== undefined, onchange:e => {
        if (e.target.checked) { r.from = 18 * 60; r.to = 6 * 60; } else { delete r.from; delete r.to; }
        draw(); }}), say("Only at some time of the day (model time)", "Jen v určitou denní dobu (modelový čas)", "Nur zu einer bestimmten Tageszeit (Modellzeit)")),
        ...(r.from === undefined ? [] : [html("div", {className:"step"}, time(say("From", "Od", "Von"), "from"), html("span", {textContent:"–"}), time(say("To", "Do", "Bis"), "to"))])]),
      html("h3", {textContent:say("Then", "Potom", "Dann")}),
      ...r.steps.map((s, i) => html("div", {className:"step"}, html("b", {textContent:kinds.find(k => k[0] === s.kind)?.[1] || ""}), ...controls(s),
        iconButton("up", say("Move up", "Posunout nahoru", "Nach oben"), () => { r.steps.splice(i - 1, 0, ...r.steps.splice(i, 1)); draw(); }, {disabled:!i}),
        iconButton("close", say("Remove the step", "Odebrat krok", "Schritt entfernen"), () => { r.steps.splice(i, 1); draw(); }))),
      add,
      html("div", {className:"actions"}, error,
        ...(known ? [html("button", {type:"button", className:"danger", textContent:say("Delete", "Smazat", "Löschen"), onclick:() => save(all => all.splice(index, 1))})] : []),
        html("button", {type:"button", textContent:say("Cancel", "Zrušit", "Abbrechen"), onclick:() => o.close()}),
        html("button", {className:"primary", textContent:say("Save", "Uložit", "Speichern")})));
  };
  form.onsubmit = e => {
    e.preventDefault();
    if (r.when.kind === "button" || r.when.kind === "time") { delete r.from; delete r.to; }
    save(all => { if (known) all[index] = r; else all.push(r); });
  };
  draw();
  o.replaceChildren(form);
  o.showModal();
}
$("#addRule").onclick = () => editRule(null);
$("#tab-rules").onclick = () => showList("rules");
