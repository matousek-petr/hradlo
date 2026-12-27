"use strict";
// Wagons with a decoder, such as one for their lights: rows under the locomotives and the
// form. Nobody drives them, see controller/wagons.rs.

const wagonOf = address => (plan.wagons || []).find(w => w.address === address);
let wagonRows = [];

function renderWagons() {
  const all = (plan.wagons || []).slice().sort((a, b) => a.name.localeCompare(b.name, LOCALE, {numeric:true}));
  wagonRows = all.map(w => {
    const a = w.address, r = {w, led:html("span", {className:"led"}), picture:html("img", {className:"loco", alt:"", hidden:true})};
    const toggle = (i, textContent, title) => html("button", {textContent, title, className:"ctl", onclick:e => command(`wagon ${a} ${i} ${e.currentTarget.getAttribute("aria-pressed") === "true" ? 0 : 1}`)});
    // the first functions with a name are at hand, the rest is under the row
    r.quick = w.functions.flatMap((n, i) => n ? [[i, toggle(i, n, `F${i} ${n}`)]] : []).slice(0, 3);
    const functions = html("div", {className:"fns"});
    r.f = fillFunctions(functions, w.functions, toggle);
    r.more = html("tr", {className:"more", hidden:!openFunctions.has(a)}, html("td"), html("td", {colSpan:5}, functions));
    const all = html("button", {textContent:say("Functions", "Funkce", "Funktionen"), className:"open-functions", onclick:() => {
      if (!openFunctions.delete(a)) openFunctions.add(a);
      r.more.hidden = !openFunctions.has(a); all.setAttribute("aria-expanded", !r.more.hidden);
    }});
    all.setAttribute("aria-expanded", !r.more.hidden);
    const others = [all, html("button", {textContent:say("Edit the wagon", "Upravit vagon", "Wagen bearbeiten"), className:"open-wagon", onclick:() => editWagon(a)})];
    const open = html("button", {title:say("Other choices", "Další volby", "Weitere Optionen"), ariaLabel:`${say("Other choices", "Další volby", "Weitere Optionen")}: ${w.name}`, className:"open", onclick:() => {
      const m = $("#rowMenu"), again = popup && popup.button === open;
      closePopup();
      if (again) return;
      m.replaceChildren(...others); openPopup(m, open);
    }}, icon("dots", "dots"));
    open.setAttribute("aria-haspopup", "true"); open.setAttribute("aria-expanded", "false");
    r.tr = html("tr", {className:"wagon", ondblclick:e => { if (!e.target.closest("button")) editWagon(a); }}, html("td", {}, r.led), html("td", {className:"num", textContent:a}),
      html("td", {className:"name", title:say("Double click: edit the wagon", "Dvojklik: upravit vagon", "Doppelklick: Wagen bearbeiten")}, r.picture, html("b", {textContent:w.name})), html("td", {className:"num"}),
      html("td", {className:"what"}, html("span", {className:"quiet", textContent:w.locomotive === undefined ? say("Wagon", "Vagon", "Wagen") : say(`Wagon, goes with ${locoName(w.locomotive)}`, `Vagon, jede s ${locoName(w.locomotive)}`, `Wagen, fährt mit ${locoName(w.locomotive)}`)})),
      html("td", {}, html("div", {className:"buttons"}, ...r.quick.map(q => q[1]), open)));
    return r;
  });
  return wagonRows.flatMap(r => [r.tr, r.more]);
}
function refreshWagons() {
  for (const r of wagonRows) {
    const on = state.wagons[r.w.address] || 0;
    r.led.className = "led" + (on ? " lit" : "");
    showPicture(r.picture, r.w.address);
    r.f.forEach((b, i) => setPressed(b, !!(on >>> i & 1)));
    for (const [i, b] of r.quick) setPressed(b, !!(on >>> i & 1));
  }
}

/// What a new vehicle is; the other form keeps the name and the address
const vehicleKind = (wagon, name, address) => html("label", {}, say("Kind", "Druh", "Art"), html("select", {onchange:() => {
  const draft = {name:name.value, address:address.value};
  if (wagon) editLoco(null, draft); else editWagon(null, draft);
}}, ...[say("Locomotive", "Lokomotiva", "Lok"), say("Wagon with a decoder", "Vagon s dekodérem", "Wagen mit Decoder")].map((textContent, i) => html("option", {textContent, selected:wagon === !!i}))));

/// Adds (address null) or edits a wagon
function editWagon(address, draft = {}) {
  const w = wagonOf(address), o = $("#dialog"), automatic = new Set(w ? w.automatic || [] : [0]);
  const [nameLabel, name] = field(say("Name", "Jméno", "Name"), w ? w.name : draft.name, null, {maxLength:60, required:true});
  const [addressLabel, addr] = field(say("DCC address", "DCC adresa", "DCC-Adresse"), address ?? draft.address, null, {type:"number", min:1, max:9983, required:true});
  const locos = plan.locomotives.slice().sort((a, b) => a.name.localeCompare(b.name, LOCALE));
  const pulls = html("select", {onchange:() => follow.hidden = !pulls.selectedIndex}, html("option", {textContent:say("none", "žádnou", "keiner")}), ...locos.map(l => html("option", {textContent:`${l.name} (${l.address})`, selected:!!w && w.locomotive === l.address})));
  const names = html("div", {className:"fields"}), inputs = [];
  fillFunctions(names, w ? w.functions : NO_FUNCTIONS, i => {
    const [label, input] = field(`F${i}`, w ? w.functions[i] : i ? "" : say("Lights", "Osvětlení", "Licht"), null, {maxLength:60});
    input.addEventListener("change", () => drawFollow());
    inputs.push(input);
    return label;
  });
  const follow = html("div", {hidden:!pulls.selectedIndex}), error = html("p", {className:"error"}), picture = pictureChoice(address, error, true);
  const drawFollow = () => {
    const box = html("div", {className:"functions"});
    fillFunctions(box, inputs.map(x => x.value.trim()), (i, label) => html("label", {className:"inline"}, html("input", {type:"checkbox", checked:automatic.has(i), onchange:e => { if (e.target.checked) automatic.add(i); else automatic.delete(i); }}), label));
    follow.replaceChildren(say("On while the locomotive is controlled", "Zapnuté, dokud je lokomotiva řízená", "Eingeschaltet, solange die Lok gesteuert wird"), box);
  };
  drawFollow();
  const save = async (change, now) => {
    const p = copy(plan);
    p.wagons ||= [];
    change(p);
    const e = await savePlan(p) || now && await picture.save(now);
    if (e) error.textContent = say("Not saved: ", "Neuloženo: ", "Nicht gespeichert: ") + e; else o.close();
  };
  o.replaceChildren(html("form", {onsubmit:e => {
    e.preventDefault();
    const functions = inputs.map(x => x.value.trim());
    while (functions.length > 9 && !functions[functions.length - 1]) functions.pop();
    const n = {address:+addr.value, name:name.value.trim(), functions}, loco = locos[pulls.selectedIndex - 1];
    if (loco) { n.locomotive = loco.address; n.automatic = [...automatic].sort((a, b) => a - b); }
    save(p => {
      const i = p.wagons.findIndex(w => w.address === address);
      if (i < 0) p.wagons.push(n); else p.wagons[i] = n;
      for (const s of (p.rules || []).flatMap(r => r.steps)) if (address !== null && s.kind === "function" && s.address === address) s.address = n.address;
    }, n.address);
  }}, html("h3", {textContent:w ? say(`Edit: ${w.name}`, `Upravit: ${w.name}`, `Bearbeiten: ${w.name}`) : say("New wagon", "Nový vagon", "Neuer Wagen")}), ...(w ? [] : [vehicleKind(true, name, addr)]), nameLabel, addressLabel, picture.box,
    html("p", {textContent:say("Names of functions, empty ones stay as F1, F2…", "Popisky funkcí, prázdné zůstanou jen jako F1, F2…", "Namen der Funktionen, leere bleiben F1, F2…")}), names,
    html("label", {}, say("Goes with the locomotive", "Jede s lokomotivou", "Fährt mit der Lok"), pulls), follow,
    html("div", {className:"actions"}, error,
      ...(w ? [html("button", {type:"button", className:"danger", textContent:say("Delete from the list", "Smazat ze seznamu", "Aus der Liste löschen"), onclick:() => save(p => { p.wagons = p.wagons.filter(w => w.address !== address); })}),
        html("button", {type:"button", textContent:say("Programming…", "Programování…", "Programmierung…"), onclick:() => { o.close(); openDecoder(address); }})] : []),
      html("button", {type:"button", textContent:say("Cancel", "Zrušit", "Abbrechen"), onclick:() => o.close()}),
      html("button", {className:"primary", textContent:say("Save", "Uložit", "Speichern")}))));
  if (!o.open) o.showModal();
}
