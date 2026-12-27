"use strict";
// Panels: named parts of the plan as tabs above it. All of them show the same layout, so
// routes and occupied tracks are common. Which one is shown is up to each open page.

let shownPanel = sessionStorage.getItem("panel"), panelReady = false;
const currentPanel = () => plan.panels.find(p => p.name === shownPanel);

/// The view to which the zoom returns: the panel, or the whole plan
function homeView() {
  const p = plan && !editor && currentPanel(), [bx, by, bw, bh] = zoom.base;
  return p ? {k:Math.min(bw / p.width, bh / p.height), x:p.x + p.width / 2, y:p.y + p.height / 2} : {k:1, x:bx + bw / 2, y:by + bh / 2};
}
/// A new panel opens by zooming from the whole plan, the others from what is visible now
function showPanel(name, added = false) {
  shownPanel = name;
  if (name === null) sessionStorage.removeItem("panel"); else sessionStorage.setItem("panel", name);
  renderPanels();
  const [x, y, width, height] = zoom.base;
  if (added) flyHome({k:1, x:x + width / 2, y:y + height / 2}, 700); else flyHome({k:zoom.k, x:zoom.x, y:zoom.y}, 450);
}
function renderPanels() {
  const p = currentPanel(), tab = (text, name) => {
    const b = html("button", {type:"button", textContent:text, onclick:() => showPanel(name)});
    b.setAttribute("role", "tab"); b.setAttribute("aria-controls", "plan"); b.setAttribute("aria-selected", (p ? p.name : null) === name);
    return b;
  };
  $("#panels").hidden = false;
  $("#panels [role=tablist]").replaceChildren(tab(say("Whole plan", "Celý plán", "Ganzer Plan"), null), ...plan.panels.map(q => tab(q.name, q.name)));
  $("#editPanel").hidden = !p;
  // the page has just been opened
  if (!panelReady) { panelReady = true; if (p) zoomAll(); }
}

/// The part of the plan that is visible now
function visiblePart() {
  const [x, y, width, height] = canvas.getAttribute("viewBox").split(" ").map(n => Math.round(n * 10) / 10);
  return {x, y, width, height};
}
/// Adds (null) or edits a panel
function editPanel(p) {
  const area = visiblePart(), middle = [area.x + area.width / 2, area.y + area.height / 2];
  const far = l => Math.hypot(l.x - middle[0], l.y - middle[1]);
  const taken = plan.panels.filter(q => q !== p).map(q => q.name);
  // the station in the middle is probably what the panel is for
  const [station] = plan.labels.filter(l => l.kind === "station" && !taken.includes(l.text) && Math.abs(l.x - middle[0]) < area.width / 2 && Math.abs(l.y - middle[1]) < area.height / 2).sort((a, b) => far(a) - far(b));
  const o = $("#dialog"), error = html("p", {className:"error"});
  const [nameLabel, name] = field(say("Name", "Název", "Name"), p ? p.name : station ? station.text : "", null, {maxLength:60, required:true});
  const move = html("input", {type:"checkbox"});
  const save = async (panels, shown, added) => {
    const e = await savePlan({...plan, panels});
    if (e) return error.textContent = say("Not saved: ", "Neuloženo: ", "Nicht gespeichert: ") + e;
    o.close();
    showPanel(shown, added);
  };
  o.replaceChildren(html("form", {onsubmit:e => {
    e.preventDefault();
    const n = {...(p && !move.checked ? p : area), name:name.value.trim()};
    save(p ? plan.panels.map(q => q.name === p.name ? n : q) : [...plan.panels, n], n.name, !p);
  }}, html("h3", {textContent:p ? say(`Edit: ${p.name}`, `Upravit: ${p.name}`, `Bearbeiten: ${p.name}`) : say("New panel", "Nový panel", "Neue Ansicht")}), nameLabel,
    p ? html("label", {className:"inline"}, move, say("Use the part of the plan that is visible now", "Použít část plánu, která je teď vidět", "Den jetzt sichtbaren Teil des Gleisplans verwenden"))
      : html("p", {textContent:say("The panel will show the part of the plan that is visible now.", "Panel ukáže část plánu, která je teď vidět.", "Die Ansicht zeigt den Teil des Gleisplans, der jetzt sichtbar ist.")}),
    html("div", {className:"actions"}, error,
      ...(p ? [html("button", {type:"button", className:"danger", textContent:say("Delete", "Smazat", "Löschen"), onclick:() => save(plan.panels.filter(q => q.name !== p.name), null)})] : []),
      html("button", {type:"button", textContent:say("Cancel", "Zrušit", "Abbrechen"), onclick:() => o.close()}),
      html("button", {className:"primary", textContent:say("Save", "Uložit", "Speichern")}))));
  o.showModal();
}
$("#addPanel").onclick = () => zoom.k === 1
  ? toast(say("First zoom the plan to the part that the panel should show.", "Nejdřív plán přibližte na část, kterou má panel ukazovat.", "Vergrößern Sie den Gleisplan zuerst auf den Teil, den die Ansicht zeigen soll."))
  : editPanel(null);
$("#editPanel").onclick = () => editPanel(currentPanel());
