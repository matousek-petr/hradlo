"use strict";
// Editing of the layout plan and locomotives. Works on a copy that is saved as a whole.

const GRID = 10, SNAP = 14;
const HINTS = {
  select: say("Click a track, switch, signal or label. Drag to move it. The key R turns a track, a switch or a signal. Drag an empty place to move the zoomed plan.", "Klikněte na kolej, výhybku, návěstidlo nebo nápis. Tažením je posunete. Klávesa R otočí kolej, výhybku nebo návěstidlo. Tažením za prázdné místo posunete přiblížený plán.", "Klicken Sie auf ein Gleis, eine Weiche, ein Signal oder eine Beschriftung. Zum Verschieben ziehen. Die Taste R dreht ein Gleis, eine Weiche oder ein Signal. Ziehen Sie eine leere Stelle, um den vergrößerten Plan zu verschieben."),
  track: say("Click to draw a track point by point. Finish it by a double click or Enter, cancel it by Esc.", "Klikáním kreslete kolej bod po bodu. Dokončíte ji dvojklikem nebo klávesou Enter, zrušíte Esc.", "Zeichnen Sie das Gleis mit Klicks Punkt für Punkt. Doppelklick oder Enter beendet es, Esc bricht ab."),
  switch: say("Click the place on the plan for the switch.", "Klikněte do plánku, kam výhybku umístit.", "Klicken Sie auf die Stelle im Gleisplan für die Weiche."),
  label: say("Click the place on the plan for the text.", "Klikněte do plánku, kam napsat text.", "Klicken Sie auf die Stelle im Gleisplan für den Text."),
  turntable: say("Click the middle of the turntable or traverser. Then draw the tracks up to its edge.", "Klikněte do středu točny nebo přesuvny. Potom k jejímu okraji dokreslete koleje.", "Klicken Sie auf die Mitte der Drehscheibe oder Schiebebühne. Zeichnen Sie danach die Gleise bis zu ihrem Rand."),
  signal: say("Click the track where the signal belongs.", "Klikněte na kolej, kam návěstidlo umístit.", "Klicken Sie auf das Gleis, zu dem das Signal gehört.")
};

function field(label, value, onChange, attrs = {}) {
  const e = html("input", {value:value ?? "", autocomplete:"off", ...attrs});
  if (onChange) e.onchange = () => onChange(e.value.trim());
  return [html("label", {}, label, e), e];
}

/// The first address after the others of the same kind that nothing in the plan has
function freeAddress({switches, lights, signals, turntables = []}, others) {
  const max = Math.max(0, ...others.map(v => v.address));
  const used = new Set([...switches, ...lights].map(v => v.address).concat(signals.flatMap(n => [n.stop, ...Object.values(n.proceed)]).concat(turntables.flatMap(t => [t.half_turn, ...t.tracks.flatMap(k => [k.command, k.other_end])])).filter(Boolean).map(c => c[0])));
  let a = max < 1016 ? max + 1 : 1;
  while (used.has(a)) a++;
  return a;
}

class Editor {
  constructor() {
    start = null;
    this.p = JSON.parse(JSON.stringify(plan));
    this.undoStack = []; this.redoStack = [];
    this.tool = "select"; this.sel = null; this.drawing = null; this.learning = null;
    this.view = bounds(this.p, 90);
    document.body.classList.add("editing");
    $("#tools").hidden = $("#properties").hidden = false;
    this.buttons = {};
    const n = (id, label) => this.buttons[id] = html("button", {textContent:label, onclick:() => this.setTool(id)});
    const b = (id, label, f, tr = "") => this.buttons[id] = html("button", {textContent:label, className:tr, onclick:f});
    $("#tools").replaceChildren(
      n("select", say("Select and move", "Vybrat a posunout", "Auswählen und verschieben")), n("track", say("+ Track", "+ Kolej", "+ Gleis")), n("switch", say("+ Switch", "+ Výhybka", "+ Weiche")), n("signal", say("+ Signal", "+ Návěstidlo", "+ Signal")), n("turntable", say("+ Turntable", "+ Točna", "+ Drehscheibe")), n("label", say("+ Label", "+ Nápis", "+ Beschriftung")),
      b("undo", say("Undo", "Zpět", "Rückgängig"), () => this.step(this.undoStack, this.redoStack)), b("redo", say("Redo", "Znovu", "Wiederholen"), () => this.step(this.redoStack, this.undoStack)),
      html("span", {className:"spacer"}),
      b("discard", say("Discard changes", "Zahodit změny", "Änderungen verwerfen"), () => this.leave()), b("save", say("Save plan", "Uložit plán", "Gleisplan speichern"), () => this.save(), "primary"));
    this.render();
  }

  // --- state and history
  change(f) {
    this.undoStack.push(JSON.stringify(this.p));
    if (this.undoStack.length > 100) this.undoStack.shift();
    this.redoStack = [];
    f(this.p);
    this.render();
  }
  step(z, to) {
    if (!z.length) return;
    to.push(JSON.stringify(this.p));
    this.p = JSON.parse(z.pop());
    this.sel = this.drawing = this.learning = null;
    this.render();
  }
  setTool(n) {
    this.finish();
    this.tool = n; this.addTo = null;
    if (n !== "select") this.sel = null;
    this.render();
  }
  leave() {
    if (this.undoStack.length && !this.confirmed) {
      this.confirmed = true;
      this.buttons.discard.textContent = say("Really discard?", "Opravdu zahodit?", "Wirklich verwerfen?");
      this.buttons.discard.classList.add("danger");
      return;
    }
    this.close();
    loadPlan();
  }
  close() {
    editor = null;
    document.body.classList.remove("editing");
    $("#plan").classList.remove("drawing");
    $("#tools").hidden = $("#properties").hidden = true;
  }
  async save() {
    this.finish();
    const error = await savePlan(this.p);
    if (error) return toast(say("Not saved: ", "Neuloženo: ", "Nicht gespeichert: ") + error);
    this.close();
    refresh();
    toast(say("The plan is saved.", "Plán je uložený.", "Der Gleisplan ist gespeichert."));
  }
  isSelected(g) { return !!this.sel && g.dataset.list === this.sel.list && +g.dataset.i === this.sel.i; }
  get selected() { return this.sel && this.p[this.sel.list][this.sel.i]; }

  // --- drawing
  render() { this.drawCanvas(); this.showProperties(); if (state) refresh(); }
  drawCanvas() {
    const s = draw(this.p, this.view);
    for (const id of Object.keys(HINTS)) setPressed(this.buttons[id], this.tool === id);
    this.buttons.undo.disabled = !this.undoStack.length; this.buttons.redo.disabled = !this.redoStack.length;
    $("#plan").classList.toggle("drawing", this.tool !== "select");
    s.querySelectorAll("text[data-list]").forEach(t => t.classList.toggle("selected", this.isSelected(t)));
    if (this.sel && this.sel.list === "sections") this.selected.lines.forEach((c, ci) => c.forEach(([x, y], bi) =>
      svg("circle", {cx:x, cy:y, r:7, class:"handle", "data-c":ci, "data-b":bi}, s)));
    this.preview = svg("path", {class:"sketch"}, s);
    s.onpointerdown = e => this.down(e);
    s.onpointermove = e => this.move(e);
    s.onpointerup = s.onpointercancel = () => this.up();
    s.ondblclick = () => { if (this.drawing) this.finish(); };
  }
  point(e, snap) {
    const b = planPoint(e.clientX, e.clientY);
    if (snap) {
      // switch centers before track ends, a slanted track should start in them
      const ends = [...this.p.switches.flatMap(v => v.symbols.map(z => [z.x, z.y])),
        ...this.p.sections.flatMap(u => u.lines.flatMap(c => [c[0], c[c.length - 1]]))];
      const k = ends.find(k => Math.hypot(k[0] - b.x, k[1] - b.y) < SNAP);
      if (k) return [...k];
      // a branch has to start exactly on the track, which may lie off the grid
      const x = Math.round(b.x / GRID) * GRID, y = this.trackY([x, b.y]);
      if (y !== b.y && Math.abs(y - b.y) < 8) return [x, y];
    }
    return [Math.round(b.x / GRID) * GRID, Math.round(b.y / GRID) * GRID];
  }

  // --- mouse and touch
  down(e) {
    if (e.button) return;
    const b = this.point(e, this.tool === "track");
    if (this.tool === "track") {
      this.drawing = this.drawing || [];
      const p = this.drawing[this.drawing.length - 1];
      if (!p || p[0] !== b[0] || p[1] !== b[1]) this.drawing.push(b);
      this.preview.setAttribute("d", linesPath([this.drawing]));
    } else if (this.tool === "switch") {
      if (this.addTo !== null) {
        const i = this.addTo;
        this.change(p => p.switches[i].symbols.push(this.newSymbol(b)));
        return this.select("switches", i, this.p.switches[i].symbols.length - 1);
      }
      const a = freeAddress(this.p, this.p.switches);
      const sensors = this.nearbySensors(b);
      this.change(p => p.switches.push({address:a, name:say(`Switch ${p.switches.length + 1}`, `Výhybka ${p.switches.length + 1}`, `Weiche ${p.switches.length + 1}`), symbols:[this.newSymbol(b)], sensors, inverted:false}));
      this.select("switches", this.p.switches.length - 1);
    } else if (this.tool === "signal") {
      this.change(p => p.signals.push({name:say(`Signal ${p.signals.length + 1}`, `Návěstidlo ${p.signals.length + 1}`, `Signal ${p.signals.length + 1}`), x:b[0], y:this.trackY(b), left:false, shunting:false, stop:null, proceed:{}, distant:false}));
      this.select("signals", this.p.signals.length - 1);
    } else if (this.tool === "turntable") {
      this.change(p => {
        const names = new Set((p.turntables ||= []).map(t => t.name)), base = say("Turntable", "Točna", "Drehscheibe");
        let name = base;
        for (let i = 2; names.has(name); i++) name = `${base} ${i}`;
        p.turntables.push({name, x:b[0], y:b[1], radius:60, time:20, tracks:[]});
        fitTracks(p, p.turntables[p.turntables.length - 1]);
      });
      this.select("turntables", this.p.turntables.length - 1);
    } else if (this.tool === "label") {
      this.change(p => p.labels.push({x:b[0], y:b[1], text:say("Label", "Nápis", "Beschriftung"), kind:"station"}));
      this.select("labels", this.p.labels.length - 1);
    } else {
      const u = e.target.closest(".handle"), g = e.target.closest("[data-list]");
      if (u) this.drag = {from:b, original:JSON.stringify(this.p), c:+u.dataset.c, b:+u.dataset.b};
      else if (g) {
        this.sel = {list:g.dataset.list, i:+g.dataset.i, z:+g.dataset.z || 0};
        this.drag = {from:b, original:JSON.stringify(this.p), z:+g.dataset.z};
        this.render();
      } else { this.sel = null; this.render(); return; }
      // capture on the canvas, which survives redrawing only until the next move
      canvas.setPointerCapture(e.pointerId); this.pointer = e.pointerId;
    }
  }
  move(e) {
    if (this.drawing) return this.preview.setAttribute("d", linesPath([[...this.drawing, this.point(e, true)]]));
    if (!this.drag) return;
    const t = this.drag, b = this.point(e, t.c !== undefined && !e.altKey);
    const o = JSON.parse(t.original)[this.sel.list][this.sel.i], v = this.selected;
    const dx = b[0] - t.from[0], dy = b[1] - t.from[1];
    if (t.c !== undefined) v.lines[t.c][t.b] = b;
    else if (this.sel.list === "sections") v.lines = o.lines.map(c => c.map(p => [p[0] + dx, p[1] + dy]));
    else if (this.sel.list === "switches") Object.assign(v.symbols[t.z], {x:o.symbols[t.z].x + dx, y:o.symbols[t.z].y + dy});
    else { v.x = o.x + dx; v.y = o.y + dy; }
    t.moved = JSON.stringify(this.p) !== t.original;
    this.drawCanvas(); canvas.setPointerCapture(this.pointer);
    refresh();
  }
  up() {
    const t = this.drag;
    this.drag = null;
    if (t && t.moved) delete this.sel.middle;
    if (t && t.moved && this.sel.list === "turntables") fitTracks(this.p, this.selected);
    if (t && t.moved) { this.undoStack.push(t.original); this.redoStack = []; this.render(); }
  }
  finish() {
    const c = this.drawing;
    this.drawing = null;
    if (!c) return;
    if (c.length < 2) return this.drawCanvas();
    const i = this.addTo;
    if (i !== null && i !== undefined) {
      this.change(p => p.sections[i].lines.push(c));
      return this.select("sections", i);
    }
    this.change(p => p.sections.push({sensor:null, name:"", lines:[c], dead_end:false, slow:false, length:null}));
    this.select("sections", this.p.sections.length - 1);
  }
  select(list, i, z = 0) { this.tool = "select"; this.addTo = null; this.sel = {list, i, z}; this.render(); }
  nearbySensors(b) {
    return this.p.sections.filter(u => u.sensor).map(u => [u.sensor, distance(b, u)])
      .filter(v => v[1] < 20).sort((a, b) => a[1] - b[1]).slice(0, 2).map(v => v[0]);
  }
  /// Height of the nearest horizontal track, so that a symbol sits exactly on it
  trackY([x, y]) {
    let n = [20, y];
    for (const c of this.p.sections.flatMap(u => u.lines)) c.slice(1).forEach((b, i) => {
      const a = c[i], d = Math.abs(a[1] - y);
      if (a[1] === b[1] && x >= Math.min(a[0], b[0]) - 20 && x <= Math.max(a[0], b[0]) + 20 && d < n[0]) n = [d, a[1]];
    });
    return n[1];
  }
  /// New switch symbol; guesses the branch direction from a slanted track nearby
  newSymbol([x, y0]) {
    const y = this.trackY([x, y0]), t = [];
    for (const right of [true, false]) for (const down of [true, false]) {
      const k = [x + (right ? 10 : -10), y + (down ? 20 : -20)];
      t.push([Math.min(1e9, ...this.p.sections.map(u => distance(k, u))), {x, y, right, down}]);
    }
    return t.sort((a, b) => a[0] - b[0])[0][1];
  }
  /// Turns the selected switch, signal or track; labels and turntables have no direction
  turn() {
    const v = !this.drag && this.selected, {list} = this.sel || {};
    if (v && list === "switches") this.change(() => {
      const m = v.symbols[this.sel.z || 0] || v.symbols[0];   // right down, left down, left up, right up
      [m.right, m.down] = m.down ? m.right ? [false, true] : [false, false] : m.right ? [true, true] : [true, false];
    });
    else if (v && list === "signals") this.change(() => v.left = !v.left);
    else if (v && list === "sections") {
      // around one place of the grid, so that the fourth turn brings the track back
      const middle = i => { const k = v.lines.flat().map(b => b[i]); return Math.round((Math.min(...k) + Math.max(...k)) / 2 / GRID) * GRID; };
      const [cx, cy] = this.sel.middle ||= [middle(0), middle(1)];
      this.change(() => v.lines = v.lines.map(c => c.map(([x, y]) => [cx + cy - y, cy - cx + x])));
    }
  }
  deleteSelected() {
    if (!this.sel) return;
    const {list, i} = this.sel;
    this.sel = null;
    this.change(p => p[list].splice(i, 1));
  }

  // --- finding an address: waits for the first change the program hears
  learn(what, done) {
    this.learning = {what, before:JSON.stringify(state[what]), done};
    this.showProperties();
  }
  onState() {
    if (!this.learning) return;
    const before = JSON.parse(this.learning.before), now = state[this.learning.what];
    const h = v => Array.isArray(v) ? v[0] : v;
    // otherwise a flickering sensor would be reported instead of the right one
    const a = Object.keys(now).find(a => !(Array.isArray(now[a]) && now[a][1]) && before[a] !== undefined
      ? h(now[a]) !== h(before[a]) && (this.learning.what === "switches" || h(now[a]) === true)
      : before[a] === undefined && h(now[a]) !== null && h(now[a]) !== undefined);
    if (this.learning.what === "sensors") for (const b in now) if (before[b] && now[b][0] === false) before[b][0] = false;
    this.learning.before = JSON.stringify(before);
    if (a === undefined) return;
    const f = this.learning.done;
    this.learning = null;
    f(+a);
  }
  learnButton(label, hint, what, f) {
    if (this.learning) return html("div", {}, html("p", {textContent:hint}),
      html("button", {type:"button", textContent:say("Stop waiting", "Přestat čekat", "Nicht mehr warten"), onclick:() => { this.learning = null; this.showProperties(); }}));
    return html("button", {type:"button", textContent:label, onclick:() => this.learn(what, f)});
  }

  // --- right panel
  showProperties() {
    const f = $("#properties"), v = this.selected, d = [];
    f.onsubmit = e => e.preventDefault();
    const heading = t => d.push(html("h3", {textContent:t}));
    const input = (...a) => { const [l, e] = field(...a); d.push(l); return e; };
    const toNumber = (t, max) => /^\d+$/.test(t) && +t >= 1 && +t <= max ? +t : null;
    const reject = t => { toast(t); this.showProperties(); };
    const checkbox = (label, on, f) => d.push(html("label", {className:"inline"},
      html("input", {type:"checkbox", checked:on, onchange:e => this.change(() => f(e.target.checked))}), label));
    const deleteButton = () => d.push(html("button", {type:"button", className:"danger", textContent:say("Delete", "Smazat", "Löschen"), onclick:() => this.deleteSelected()}));
    if (!v) {
      heading(say("Layout plan", "Plán kolejiště", "Gleisplan"));
      d.push(html("p", {textContent:HINTS[this.tool]}));
      if (this.tool === "select") {
        const n = this.p.sections.filter(u => u.sensor === null).length;
        if (n) d.push(html("p", {textContent:say(`Highlighted tracks have no number of a sensor yet: ${n}`, `Zvýrazněné koleje ještě nemají číslo snímače: ${n}`, `Hervorgehobene Gleise haben noch keine Meldernummer: ${n}`)}));
        input(say("Name of the layout", "Název kolejiště", "Name der Anlage"), this.p.name, t => t ? this.change(p => p.name = t) : reject(say("Fill in the name.", "Vyplňte název.", "Geben Sie den Namen ein.")), {maxLength:60});
        input(say("Name of the command station", "Název centrály", "Name der Zentrale"), this.p.command_station_name, t => this.change(p => p.command_station_name = t), {maxLength:60, title:say("An empty field shows the name that the command station reports", "Prázdné pole ukáže název, který o sobě hlásí sama centrála", "Ein leeres Feld zeigt den Namen, den die Zentrale meldet")});
        d.push(html("p", {textContent:say(`Connection: ${state.system}, ${state.address}. You can change it when the application starts.`, `Připojení: ${state.system}, ${state.address}. Změníte ho při spuštění aplikace.`, `Verbindung: ${state.system}, ${state.address}. Ändern lässt sie sich beim Start der Anwendung.`)}));
        if (state.bridged) checkbox(say("Swap straight and diverging for all switches and signals", "Prohodit přímo a odbočku u všech výhybek a návěstidel", "Gerade und abzweigend für alle Weichen und Signale vertauschen"), this.p.swapped_outputs, x => this.p.swapped_outputs = x);
        d.push(html("button", {type:"button", className:"danger", textContent:say("Start with an empty plan", "Začít s prázdným plánem", "Mit leerem Gleisplan beginnen"),
          onclick:() => { this.change(p => { p.sections = []; p.switches = []; p.labels = []; p.signals = []; p.trains = []; delete p.turntables; delete p.rules; }); toast(say("The plan is empty. Get it back by the button Undo.", "Plán je prázdný. Vrátíte ho tlačítkem Zpět.", "Der Gleisplan ist leer. Zurück holen Sie ihn mit der Schaltfläche Rückgängig.")); }}));
      }
    } else if (this.sel.list === "turntables") {
      tableProperties(this, v, {heading, input, checkbox, reject, toNumber, add:(...e) => d.push(...e), deleteButton});
    } else if (this.sel.list === "sections") {
      heading(say("Track", "Kolej", "Gleis"));
      input(say("Name", "Název", "Name"), v.name, t => this.change(() => v.name = t), {maxLength:60});
      input(say("Number of the occupancy sensor", "Číslo snímače obsazení", "Nummer des Belegtmelders"), v.sensor, t => {
        const n = toNumber(t, 4096);
        if (t && n === null) return reject(say("A sensor number is 1 to 4096.", "Číslo snímače je 1 až 4096.", "Eine Meldernummer ist 1 bis 4096."));
        this.change(() => v.sensor = n);
      }, {inputMode:"numeric"});
      if (state.bridged) d.push(html("p", {textContent:say(`For this command station it is: ${state.sensorNumbers}.`, `U této centrály je to ${state.sensorNumbers}.`, `Bei dieser Zentrale ist das: ${state.sensorNumbers}.`)}));
      d.push(this.learnButton(say("Find the sensor by a train", "Zjistit snímač vlakem", "Melder mit einem Zug finden"), say("Drive a train into this section, the number is then filled in…", "Vjeďte vlakem do tohoto úseku, číslo se potom doplní…", "Fahren Sie mit einem Zug in diesen Abschnitt, die Nummer wird dann eingetragen…"), "sensors",
        a => { this.change(() => v.sensor = a); toast(say(`Sensor ${a} set.`, `Snímač ${a} nastaven.`, `Melder ${a} eingetragen.`)); }));
      d.push(html("button", {type:"button", textContent:say("Draw another part", "Přikreslit další část", "Weiteren Teil zeichnen"), onclick:() => {
        const i = this.sel.i; this.setTool("track"); this.addTo = i; }}));
      input(say("Length in cm (for the simulator)", "Délka v cm (pro simulátor)", "Länge in cm (für den Simulator)"), v.length, t => {
        const n = toNumber(t, 100000);
        if (t && n === null) return reject(say("A length is 1 to 100000 cm.", "Délka je 1 až 100000 cm.", "Eine Länge ist 1 bis 100000 cm."));
        this.change(() => v.length = n);
      }, {inputMode:"numeric"});
      if (v.sensor) input(say("Believe free after (s)", "Uvolnění brát po (s)", "Freimeldung verzögern um (s)"), v.free_delay ? v.free_delay.toLocaleString(LOCALE) : "", t => {
        const n = +t.trim().replace(",", ".");
        if (!(n >= 0 && n <= 60)) return reject(say("A delay is 0 to 60 s.", "Zpoždění je 0 až 60 s.", "Eine Verzögerung ist 0 bis 60 s."));
        this.change(() => v.free_delay = Math.round(n * 10) / 10);
      }, {inputMode:"decimal", title:say("Hides short losses of contact", "Skryje krátké výpadky kontaktu", "Überbrückt kurze Kontaktverluste")});
      checkbox(say("Dead end (a buffer stop at its end)", "Kusá kolej (na konci zarážedlo)", "Stumpfgleis (am Ende ein Prellbock)"), v.dead_end, x => v.dead_end = x);
      checkbox(say("Slow section (automatic trains do not speed up here)", "Pomalý úsek (automatické vlaky tu nezrychlí)", "Langsamer Abschnitt (automatische Züge beschleunigen hier nicht)"), v.slow, x => v.slow = x);
      deleteButton();
    } else if (this.sel.list === "signals") {
      heading(say("Signal", "Návěstidlo", "Signal"));
      input(say("Name", "Název", "Name"), v.name, t => this.change(() => v.name = t), {maxLength:60});
      checkbox(say("For trains going left", "Platí pro jízdu doleva", "Für Züge nach links"), v.left, x => v.left = x);
      checkbox(say("Shunting signal", "Seřaďovací (posun)", "Rangiersignal"), v.shunting, x => {
        v.shunting = x;
        const c = v.proceed.shunting || v.proceed.clear || Object.values(v.proceed)[0];
        v.proceed = c ? {[x ? "shunting" : "clear"]:c} : {};
      });
      if (!v.shunting) checkbox(say("Has a distant signal (entry from a long line)", "Má předvěst (vjezd z dlouhé trati)", "Hat ein Vorsignal (Einfahrt von einer langen Strecke)"), v.distant, x => v.distant = x);
      d.push(html("h4", {textContent:say("Commands for aspects", "Povely pro návěsti", "Befehle für Signalbegriffe")}), aspectTable(v, f => this.change(f), reject),
        html("p", {textContent:v.shunting ? say("Without an address the signal changes only on the plan.", "Bez adresy se návěstidlo mění jen na plánku.", "Ohne Adresse ändert sich das Signal nur im Gleisplan.")
          : say("Fill in only the aspects the signal has. Instead of a missing one it shows a stricter one. Without addresses it changes only on the plan.", "Vyplňte jen návěsti, které návěstidlo umí. Místo chybějící ukáže přísnější. Bez adres se mění jen na plánku.", "Tragen Sie nur die Begriffe ein, die das Signal hat. Statt eines fehlenden zeigt es einen strengeren. Ohne Adressen ändert es sich nur im Gleisplan.")}));
      deleteButton();
    } else if (this.sel.list === "switches") {
      heading(say("Switch", "Výhybka", "Weiche"));
      input(say("Name", "Název", "Name"), v.name, t => this.change(() => v.name = t), {maxLength:60});
      d.push(html("button", {type:"button", textContent:say("Turn the diverging leg", "Otočit odbočku", "Abzweigenden Strang drehen"), title:say("Key R", "Klávesa R", "Taste R"), onclick:() => this.turn()}));
      const symbol = v.symbols[this.sel.z || 0] || v.symbols[0];
      checkbox(say("Lies on a slanted track (the diverging leg is level)", "Leží na šikmé koleji (odbočka vodorovně)", "Liegt auf einem schrägen Gleis (der abzweigende Strang ist waagerecht)"), !!symbol.slanted, x => symbol.slanted = x);
      input(say("Address", "Adresa", "Adresse"), v.address, t => {
        const n = toNumber(t, 2048);
        if (n === null) return reject(say("The address of a switch is 1 to 2048.", "Adresa výhybky je 1 až 2048.", "Die Adresse einer Weiche ist 1 bis 2048."));
        this.change(() => v.address = n);
      }, {inputMode:"numeric"});
      d.push(this.learnButton(say("Find the address by moving it", "Zjistit adresu přestavením", "Adresse durch Stellen finden"), say("Move the switch by another throttle, the address is filled in by itself…", "Přestavte výhybku jiným ovladačem, adresa se doplní sama…", "Stellen Sie die Weiche mit einem anderen Fahrregler, die Adresse wird von selbst eingetragen…"), "switches",
        a => { this.change(() => v.address = a); toast(say(`Address ${a} set.`, `Adresa ${a} nastavena.`, `Adresse ${a} eingetragen.`)); }));
      checkbox(say("Wired the other way round (tick it when the switch moves opposite to the plan)", "Obráceně zapojená (zaškrtněte, když se přestavuje opačně než na plánku)", "Umgekehrt verdrahtet (anhaken, wenn die Weiche entgegengesetzt zum Gleisplan stellt)"), !!v.inverted, x => v.inverted = x);
      checkbox(say("Speed 60 over the diverging leg (otherwise 40), for the signals", "Odbočkou rychlostí 60 (jinak 40), pro návěstidla", "Geschwindigkeit 60 über den abzweigenden Strang (sonst 40), für die Signale"), !!v.fast, x => v.fast = x);
      input(say("Do not move it when these sensors are occupied", "Nepřestavovat, když jsou obsazené snímače", "Nicht stellen, wenn diese Melder besetzt sind"), v.sensors.join(", "), t => {
        const h = t.split(/[\s,;]+/).filter(Boolean).map(x => toNumber(x, 4096));
        if (h.includes(null)) return reject(say("Enter numbers of sensors separated by commas.", "Zadejte čísla snímačů oddělená čárkou.", "Geben Sie die Meldernummern durch Kommas getrennt ein."));
        this.change(() => v.sensors = h);
      }, {title:say("Numbers separated by commas", "Čísla oddělená čárkou", "Nummern durch Kommas getrennt")});
      if (!v.sensors.length) d.push(html("p", {className:"error", textContent:say("Without sensors the switch can be moved even under a train.", "Bez snímačů půjde výhybka přestavit i pod vlakem.", "Ohne Melder lässt sich die Weiche auch unter einem Zug stellen.")}));
      d.push(html("button", {type:"button", textContent:say("Add a second symbol", "Přidat druhou značku", "Zweites Symbol hinzufügen"), title:say("For a crossover with one address", "Pro kolejovou spojku se společnou adresou", "Für eine Gleisverbindung mit einer Adresse"),
        onclick:() => { const i = this.sel.i; this.setTool("switch"); this.addTo = i; }}));
      deleteButton();
    } else {
      heading(say("Label", "Nápis", "Beschriftung"));
      input(say("Text", "Text", "Text"), v.text, t => t ? this.change(() => v.text = t) : reject(say("Fill in the text.", "Vyplňte text.", "Geben Sie den Text ein.")), {maxLength:60});
      const c = html("select", {onchange:e => this.change(() => v.kind = e.target.value)},
        ...[["station", say("Name of a station", "Název stanice", "Name eines Bahnhofs")], ["track", say("Number of a track (in its axis)", "Číslo koleje (v ose koleje)", "Gleisnummer (in der Gleisachse)")], ["direction", say("Direction, small letters", "Směr, malé písmo", "Richtung, kleine Schrift")]].map(([value, textContent]) => html("option", {value, textContent, selected:v.kind === value})));
      d.push(html("label", {}, say("Kind", "Druh", "Art"), c));
      deleteButton();
    }
    f.replaceChildren(...d);
  }
}

$("#edit").onclick = () => { editor = new Editor(); showView(); };
addEventListener("keydown", e => {
  if (!editor || e.target.closest("input,select")) return;
  const m = e.metaKey || e.ctrlKey, k = e.key.toLowerCase();
  if (m && k === "z") { e.preventDefault(); e.shiftKey ? editor.step(editor.redoStack, editor.undoStack) : editor.step(editor.undoStack, editor.redoStack); }
  else if (m && k === "y") { e.preventDefault(); editor.step(editor.redoStack, editor.undoStack); }
  else if (e.key === "Enter" && editor.drawing) editor.finish();
  else if (e.key === "Escape") { if (editor.drawing) { editor.drawing = null; editor.drawCanvas(); refresh(); } else editor.setTool("select"); }
  else if (e.key === "Delete" || e.key === "Backspace") editor.deleteSelected();
  else if (k === "r" && !m && !e.altKey) editor.turn();
});

/// Other locomotives that go in the same train with this one, see controller/coupling.rs
function couplingChoice(address) {
  const leader = address === null ? null : leaderOf(address), box = html("div", {className:"coupling"});
  const own = plan.locomotives.find(l => l.address === address), all = copy(own && own.helpers || []);
  const free = () => plan.locomotives.filter(l => l.address !== address && !(l.helpers || []).length && [null, address].includes(leaderOf(l.address)) && !all.some(h => h.address === l.address))
    .sort((a, b) => a.name.localeCompare(b.name, LOCALE));
  const check = (name, h, key) => html("label", {className:"inline"}, html("input", {type:"checkbox", checked:!!h[key], onchange:e => { if (e.target.checked) h[key] = true; else delete h[key]; }}), name);
  const draw = () => {
    const others = free(), add = html("select", {ariaLabel:say("Couple a locomotive", "Přivěsit lokomotivu", "Lok kuppeln"), onchange:() => { all.push({address:others[add.selectedIndex - 1].address, functions:true}); draw(); }},
      html("option", {textContent:say("Couple a locomotive…", "Přivěsit lokomotivu…", "Lok kuppeln…"), selected:true}), ...others.map(l => html("option", {textContent:`${l.name} (${l.address})`})));
    box.replaceChildren(html("h3", {textContent:say("Several locomotives in one train", "Více lokomotiv v jednom vlaku", "Mehrere Loks in einem Zug")}),
      ...(leader !== null ? [html("p", {textContent:say(`It is coupled to ${locoName(leader)}, which leads the train.`, `Je přivěšená k ${locoName(leader)}, která vlak vede.`, `Sie ist an ${locoName(leader)} gekuppelt, diese führt den Zug.`)})] : [
        ...all.map((h, i) => html("div", {className:"step"}, html("b", {textContent:locoName(h.address)}),
          check(say("turned round", "otočená opačně", "umgedreht"), h, "reversed"), check(say("same functions", "stejné funkce", "gleiche Funktionen"), h, "functions"),
          html("label", {className:"inline"}, say("speed %", "rychlost %", "Tempo %"), html("input", {type:"number", min:50, max:150, required:true, value:h.speed ?? 100, onchange:e => { h.speed = +e.target.value; }})),
          iconButton("close", say("Uncouple", "Odvěsit", "Abkuppeln"), () => { all.splice(i, 1); draw(); }, {ariaLabel:`${say("Uncouple", "Odvěsit", "Abkuppeln")}: ${locoName(h.address)}`}))),
        ...(all.length ? [html("p", {textContent:say("They go together: speed, direction and stops. If one is faster, change its speed.", "Jedou společně: rychlost, směr i zastavení. Když je některá rychlejší, upravte její rychlost.", "Sie fahren gemeinsam: Tempo, Richtung und Halt. Ist eine schneller, ändern Sie ihr Tempo.")})] : []),
        ...(others.length ? [add] : [])]));
  };
  draw();
  return {box, get:() => leader === null ? all : []};
}

/// Adds (address null) or edits a locomotive
function editLoco(address, draft = {}) {
  const v = plan.locomotives.find(l => l.address === address), o = $("#dialog");
  const [nameLabel, name] = field(say("Name", "Jméno", "Name"), v ? v.name : draft.name, null, {maxLength:60, required:true});
  const [addressLabel, addr] = field(say("DCC address", "DCC adresa", "DCC-Adresse"), address ?? draft.address, null, {type:"number", min:1, max:9983, required:true});
  const names = html("div", {className:"fields"}), fnFields = [];
  fillFunctions(names, v ? v.functions : NO_FUNCTIONS, i => {
    const [label, input] = field(`F${i}`, v ? v.functions[i] : i ? "" : say("Lights", "Světla", "Licht"), null, {maxLength:60});
    fnFields.push(input);
    return label;
  });
  const error = html("p", {className:"error"}), picture = pictureChoice(address, error), coupling = couplingChoice(address);
  const save = async (onChange, now) => {
    const p = JSON.parse(JSON.stringify(plan));
    onChange(p);
    const e = await savePlan(p) || now && await picture.save(now);
    if (e) error.textContent = say("Not saved: ", "Neuloženo: ", "Nicht gespeichert: ") + e; else o.close();
  };
  const f = html("form", {onsubmit:e => {
    e.preventDefault();
    const functions = fnFields.map(x => x.value.trim());
    // older versions can open the plan when only F0-F8 have names
    while (functions.length > 9 && !functions[functions.length - 1]) functions.pop();
    const n = {address:+addr.value, name:name.value.trim(), functions}, helpers = coupling.get();
    if (helpers.length) n.helpers = helpers;
    save(p => {
      const i = p.locomotives.findIndex(l => l.address === address);
      if (i < 0) p.locomotives.push(n); else p.locomotives[i] = n;
      for (const t of p.trains) if (t.address === address) t.address = n.address;
      for (const h of p.locomotives.flatMap(l => l.helpers || [])) if (h.address === address) h.address = n.address;
      for (const w of p.wagons || []) if (address !== null && w.locomotive === address) w.locomotive = n.address;
      for (const r of p.rules || []) {
        if (r.train === address) r.train = n.address;
        for (const s of r.steps) if (s.kind === "function" && s.address === address) s.address = n.address;
      }
    }, n.address);
  }}, html("h3", {textContent:v ? say(`Edit: ${v.name}`, `Upravit: ${v.name}`, `Bearbeiten: ${v.name}`) : say("New locomotive", "Nová lokomotiva", "Neue Lok")}), ...(v ? [] : [vehicleKind(false, name, addr)]), nameLabel, addressLabel, picture.box,
    html("p", {textContent:say("Names of functions, empty ones stay as F1, F2…", "Popisky funkcí, prázdné zůstanou jen jako F1, F2…", "Namen der Funktionen, leere bleiben F1, F2…")}),
    names, coupling.box,
    html("div", {className:"actions"}, error,
      ...(v ? [html("button", {type:"button", className:"danger", textContent:say("Delete from the list", "Smazat ze seznamu", "Aus der Liste löschen"), onclick:async () => {
        await command(`release ${address}`, true);
        save(p => {
          p.locomotives = p.locomotives.filter(l => l.address !== address);
          p.trains = p.trains.filter(t => t.address !== address);
          for (const l of p.locomotives) if (l.helpers) l.helpers = l.helpers.filter(h => h.address !== address);
          for (const w of p.wagons || []) if (w.locomotive === address) delete w.locomotive;
        });
      }})] : []),
      ...(v ? [html("button", {type:"button", textContent:say("Programming…", "Programování…", "Programmierung…"), onclick:() => { o.close(); openDecoder(address); }})] : []),
      html("button", {type:"button", textContent:say("Cancel", "Zrušit", "Abbrechen"), onclick:() => o.close()}),
      html("button", {className:"primary", textContent:say("Save", "Uložit", "Speichern")})));
  o.replaceChildren(f);
  if (!o.open) o.showModal();
}
