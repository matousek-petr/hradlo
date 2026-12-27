"use strict";
// Sending a train to a track: the user clicks on the destination and the program finds the way.

class JourneyForm {
  /// `measuring` = choose the way on which the speed is measured
  constructor(address, measuring = false) {
    start = null; this.measuring = measuring;
    this.live = true;                                // names of trains stay on the plan
    this.points = [];                                // chosen by the user, the last one is the destination
    this.answer = null; this.problem = null; this.choosing = false;
    this.shunting = !measuring;                      // may turn behind a signal instead of going around
    document.body.classList.add("editing", "timetable");
    $("#properties").hidden = false;
    const free = this.choices();
    this.choose(address ?? (free.find(l => this.standsAt(l.address) !== null) || free[0]).address);
  }
  close() {
    timetable = null;
    hideRide();
    document.body.classList.remove("editing", "timetable");
    $("#properties").hidden = true;
    renderAll(); refresh();
  }
  choices() {
    return plan.locomotives.filter(l => !isAutomatic(l.address)).sort((a, b) => a.name.localeCompare(b.name, LOCALE));
  }
  /// The track where the program knows the train, where it stood before the program was closed,
  /// or where its timetable starts
  standsAt(address) {
    const r = run(address), t = plan.trains.find(t => t.address === address);
    if (r) return r.section === null ? null : plan.sections[r.section].sensor;
    const o = offers().find(p => p.address === address);
    if (o) return o.problem || o.moving || o.section === null ? null : plan.sections[o.section].sensor;
    const home = t && t.stops[0].tracks[0].sensor, i = t ? sectionWith(home) : -1;
    const guest = state.automation.trains.some(o => o.section === i);
    return t && !guest && (state.sensors[home] || [])[0] === true ? home : null;
  }
  choose(address) {
    const t = plan.trains.find(t => t.address === address) || {station_speed:40, line_speed:60, functions:[0]};
    this.address = address; this.from = this.standsAt(address); this.departure = "any"; // until the user chooses a side, the shorter way
    this.facesLeft = null;                           // only if the user has said it
    this.speeds = {station_speed:t.station_speed, line_speed:t.line_speed}; this.functions = t.functions.slice();
    this.render();
    this.check();
  }
  /// Click on a track of the plan
  pick(i) {
    const {sensor} = plan.sections[i];
    if (sensor === null) return toast(say("This track has no sensor, a train would not know where to stop.", "Tahle kolej nemá snímač, vlak by na ní nepoznal, kde zastavit.", "Dieses Gleis hat keinen Melder, ein Zug wüsste nicht, wo er anhalten soll."));
    if (this.from === null || this.choosing) { this.from = sensor; this.choosing = false; }
    else if (this.points.length && this.points[this.points.length - 1].sensor === sensor) this.points.pop();
    else this.points.push({sensor, turn:false, time:null, wait:null});
    this.check();
  }
  sectionClass(i) {
    const {sensor} = plan.sections[i];
    if (sensor === null) return "";
    if (sensor === this.from || this.points.some(p => p.sensor === sensor)) return " picked";
    return this.answer && this.answer.sections.includes(i) ? " way" : "";
  }
  /// What the result depends on; the way is looked for again when it changes
  situation() {
    const seen = plan.sections.map(u => +((state.sensors[u.sensor] || [])[0] === true)).join("");
    const trains = state.automation.trains.map(t => `${t.address} ${t.section} ${isAutomatic(t.address)}`);
    const moving = state.throttles.some(l => l.address === this.address && l.speed > 0);
    return `${seen} ${trains} ${moving} ${state.power} ${state.connected}`;
  }
  onState() {
    if (this.known !== this.situation() && Date.now() - this.checked > 700) this.check();
  }
  async check() {
    const asked = this.asked = {};
    this.known = this.situation(); this.checked = Date.now();
    let problem = this.from === null ? say("Click the track on the plan where the train stands.", "Klikněte v plánku na kolej, kde vlak stojí.", "Klicken Sie im Gleisplan auf das Gleis, auf dem der Zug steht.") : this.choosing ? say("Click the track on the plan where the train really stands.", "Klikněte v plánku na kolej, kde vlak opravdu stojí.", "Klicken Sie im Gleisplan auf das Gleis, auf dem der Zug wirklich steht.")
      : !this.points.length ? say("Click the track on the plan where the train should go.", "Klikněte v plánku na kolej, kam má vlak dojet.", "Klicken Sie im Gleisplan auf das Gleis, auf das der Zug fahren soll.") : null, answer = null;
    const waiting = !!problem;
    if (!problem) try {
      const o = await fetch("/journey/check", {method:"POST", headers:{"X-Hradlo-Panel":"1"}, body:JSON.stringify({address:this.address, from:this.from,
        points:this.points, departure:this.departure, faces_left:this.facesLeft, shunting:this.shunting, ...this.speeds, functions:this.functions})}), t = await o.text();
      if (o.ok) answer = JSON.parse(t); else problem = capital(t) + ".";
    } catch { problem = say("The program does not respond.", "Program neodpovídá.", "Das Programm antwortet nicht."); }
    await null;                                      // when called from the constructor
    if (this.asked !== asked || timetable !== this) return;
    this.answer = answer;
    const warning = answer && answer.warning && capital(answer.warning) + ".";
    text(this.result, problem || warning || say("The way is free. It is highlighted on the plan.", "Cesta je volná. V plánku je zvýrazněná.", "Der Weg ist frei. Er ist im Gleisplan hervorgehoben."));
    this.result.className = problem ? waiting ? "" : "error" : answer.ready ? "" : "error";
    this.goButton.disabled = !answer || !answer.ready;
    this.showPoints(); this.showShunting(); this.showLengths();
    showRide(answer && answer.round, {...this.speeds, stops:answer ? answer.waits.map(wait => ({wait})) : []}, sectionWith(this.from));
    refresh();
  }
  /// Points of the way; those where the train has to turn are added by the program
  allPoints() {
    if (!this.answer) return this.points.map((p, i) => ({...p, own:i, turns:p.turn}));
    let k = 0;
    return this.answer.journey.points.map((p, i) => {
      const own = this.points[k], same = own && own.sensor === p.sensor && own.turn === p.turn;
      return {...p, own:same ? k++ : null, next:k, turns:this.answer.turns[i], shunted:this.answer.shunted[i]};
    });
  }
  /// How long a stop usually takes: as in the timetable of this train
  usualWait(sensor) {
    const t = plan.trains.find(t => t.address === this.address), s = t && t.stops.find(s => s.wait && s.tracks.some(k => k.sensor === sensor));
    return s ? s.wait : 20;
  }
  /// Changes a point of the way; a place added by the program becomes chosen by the user
  change(p, values) {
    if (p.own === null) this.points.splice(p.next, 0, {sensor:p.sensor, turn:true, time:null, wait:null, ...values}); else Object.assign(this.points[p.own], values);
    this.shown = null; this.check();
  }
  /// Only where the way contains shunting, or the user has turned it off
  showShunting() {
    if (this.measuring) return;
    const used = !!this.answer && this.answer.shunted.includes(true);
    if (used || !this.points.length) this.offered = used;
    this.shuntBox.hidden = !this.offered;
    this.shuntBox.firstChild.checked = this.shunting;
  }
  allowShunting(on) {
    // places behind a signal are no use without it
    if (!on) for (const p of this.allPoints().filter(p => p.shunted && p.own !== null).reverse()) this.points.splice(p.own, 1);
    this.shunting = on; this.check();
  }
  showPoints() {
    const all = this.allPoints(), fixed = !!run(this.address), a = this.answer;
    const key = JSON.stringify([this.from, this.choosing, fixed, this.departure, all, a && [a.left, a.forward, a.known]]);
    if (key === this.shown) return;
    this.shown = key;
    const button = (textContent, title, onclick, className = "") => html("button", {type:"button", textContent, title, onclick, className});
    const first = html("div", {className:"stop" + (this.from === null || this.choosing ? " active" : "")},
      html("div", {className:"head"}, html("b", {textContent:this.from === null ? say("From where?", "Odkud?", "Von wo?") : say(`From track ${trackName(this.from)}`, `Z koleje ${trackName(this.from)}`, `Von Gleis ${trackName(this.from)}`)}),
        ...(this.from === null || fixed ? [] : [button(this.choosing ? say("Keep", "Nechat", "Behalten") : say("Change", "Změnit", "Ändern"), say("Choose the track where the train stands by a click on the plan", "Kolej, kde vlak stojí, vyberete kliknutím v plánku", "Wählen Sie das Gleis, auf dem der Zug steht, mit einem Klick im Gleisplan"), () => { this.choosing = !this.choosing; this.check(); })])),
      html("div", {className:"track"}, html("label", {className:"inline"}, say("Leaves", "Vyjede", "Abfahrt"), sideChoice(say("Leaves", "Vyjede", "Abfahrt"),
        this.departure !== "any" ? this.departure : a ? a.left ? "left" : "right" : "", x => { this.departure = x; this.check(); }))));
    if (a) first.append(html("div", {className:"track"}, html("label", {className:"inline"}, say("Goes", "Pojede", "Fahrt"), html("select", {ariaLabel:say("Goes", "Pojede", "Fahrt"), onchange:e => {
      this.facesLeft = a.left === (e.target.value === "1"); this.check(); }},
      html("option", {value:1, textContent:say("locomotive forward", "lokomotivou vpřed", "Lok vorwärts"), selected:a.forward}), html("option", {value:0, textContent:say("locomotive backward", "lokomotivou vzad", "Lok rückwärts"), selected:!a.forward})))));
    if (a && !a.known) first.append(html("p", {textContent:say("Hradlo does not know which way the locomotive is facing. Check that it will go in the right direction.", "Hradlo neví, kam je lokomotiva otočená. Zkontrolujte, že pojede správným směrem.", "Hradlo weiß nicht, wie herum die Lok steht. Prüfen Sie, dass sie in die richtige Richtung fährt.")}));
    const last = all.length - 1;
    this.list.replaceChildren(first, ...all.map((p, i) => {
      const box = html("div", {className:"stop"}, html("div", {className:"head"}, html("b", {textContent:`${i === last ? say("Destination", "Cíl", "Ziel") : p.shunted ? say("Shunting", "Posun", "Rangieren") : p.wait === null ? say("Through", "Přes", "Über") : say("Stop", "Zastávka", "Halt")}: ${trackName(p.sensor)}`}),
        ...(p.own === null ? [] : [iconButton("close", i === last ? say("Remove the destination", "Odebrat cíl", "Ziel entfernen") : say("Remove from the way", "Odebrat z cesty", "Aus dem Weg entfernen"), () => { this.points.splice(p.own, 1); this.check(); })])));
      if (this.measuring) return box;
      if (i < last && !(p.shunted && p.wait === null)) {
        const stops = html("div", {className:"track"}, html("label", {className:"inline", title:say("The train stops here, waits and goes on", "Vlak tu zastaví, počká a jede dál", "Der Zug hält hier an, wartet und fährt weiter")},
          html("input", {type:"checkbox", checked:p.wait !== null, onchange:e => this.change(p, {wait:e.target.checked ? this.usualWait(p.sensor) : null})}), say("it stops here", "zastaví tu", "hält hier an")));
        if (p.wait !== null) stops.append(html("label", {className:"inline"}, say("for", "na", "für"), html("input", {type:"number", min:0, max:3600, step:1, value:p.wait, ariaLabel:say(`Seconds of the stop, ${trackName(p.sensor)}`, `Zastávka v sekundách, ${trackName(p.sensor)}`, `Dauer des Halts in Sekunden, ${trackName(p.sensor)}`), onchange:e => {
          const wait = parseFloat(e.target.value.replace(",", "."));
          this.change(p, wait >= 0 && wait <= 3600 ? {wait} : {});
        }}), "s"));
        box.append(stops);
      }
      const row = html("div", {className:"track"});
      if (p.shunted && i < last) row.append(html("span", {textContent:say("it changes direction behind the switches", "změní směr za výhybkami", "wechselt hinter den Weichen die Richtung")}));
      else if (i < last && p.own !== null) row.append(html("label", {className:"inline", title:say("The train goes back from here", "Vlak odtud pojede zpátky", "Der Zug fährt von hier zurück")},
        html("input", {type:"checkbox", checked:p.turns, disabled:p.turns && !p.turn, onchange:e => { this.points[p.own].turn = e.target.checked; this.check(); }}), say("it changes direction here", "změní tu směr", "wechselt hier die Fahrtrichtung")));
      else if (i < last) row.append(html("span", {textContent:say("it has to change direction here", "tady musí změnit směr", "muss hier die Fahrtrichtung wechseln")}));
      if (a && (i === last || p.turns || p.wait !== null)) row.append(html("label", {className:"inline", title:say("How long after entering the track the train should stand", "Za jak dlouho od vjezdu na kolej má vlak stát", "Wie lange nach der Einfahrt ins Gleis der Zug stehen soll")}, say("stops in", "zastaví za", "hält nach"),
        html("input", {type:"number", min:0, max:300, step:.1, value:p.time, ariaLabel:say(`Stops in, ${trackName(p.sensor)}`, `Zastaví za, ${trackName(p.sensor)}`, `Hält nach, ${trackName(p.sensor)}`), onchange:e => {
          const time = parseFloat(e.target.value.replace(",", "."));
          this.change(p, time >= 0 && time <= 300 ? {time} : {});
        }}), "s"));
      if (row.childNodes.length) box.append(row);
      return box;
    }));
  }
  render() {
    const f = $("#properties"), loco = plan.locomotives.find(l => l.address === this.address);
    this.shown = null;
    if (this.measuring) return this.renderMeasuring(f);
    f.onsubmit = e => { e.preventDefault(); this.go(); };
    const percent = (label, key) => {
      const shown = html("output", {textContent:`${this.speeds[key]} %`});
      return html("label", {}, html("span", {className:"between"}, label, shown), html("input", {type:"range", min:5, max:100, step:5, value:this.speeds[key],
        oninput:e => { this.speeds[key] = +e.target.value; shown.textContent = `${this.speeds[key]} %`; }, onchange:() => this.check()}));
    };
    this.list = html("div", {className:"points"});
    this.shuntBox = html("label", {className:"inline", hidden:true}, html("input", {type:"checkbox", checked:true, onchange:e => this.allowShunting(e.target.checked)}),
      say("shunt in the station, do not go around", "posunovat ve stanici, neobjíždět kolejiště", "im Bahnhof rangieren, nicht außen herum fahren"));
    this.result = html("p", {role:"status"});
    this.goButton = html("button", {className:"primary", textContent:say("Go", "Jet", "Losfahren"), disabled:true});
    f.replaceChildren(html("h3", {textContent:say("Send a train", "Poslat vlak", "Zug senden")}),
      html("p", {textContent:say("Click the destination on the plan. With more tracks, the last one is the destination, the train goes through the others and can stop on them.", "Klikněte v plánku na cíl. Při více kolejích je cíl ta poslední, přes ostatní vlak projede a může na nich zastavit.", "Klicken Sie im Gleisplan auf das Ziel. Bei mehreren Gleisen ist das letzte das Ziel, durch die anderen fährt der Zug hindurch und kann dort anhalten.")}),
      html("label", {}, say("Locomotive", "Lokomotiva", "Lok"), html("select", {onchange:e => { this.points = []; this.choosing = false; this.choose(+e.target.value); }},
        ...this.choices().map(l => html("option", {value:l.address, textContent:`${l.name} (${l.address})`, selected:l.address === this.address})))),
      this.list, this.shuntBox, percent(say("Speed in stations and on switches", "Rychlost ve stanicích a na výhybkách", "Geschwindigkeit in Bahnhöfen und auf Weichen"), "station_speed"), percent(say("Speed on the line", "Rychlost na trati", "Geschwindigkeit auf der Strecke"), "line_speed"),
      functionChoice(loco.functions, this.functions, on => { this.functions = on; this.check(); }),
      html("div", {className:"result"}, this.result, html("div", {className:"actions"},
        html("button", {type:"button", textContent:say("Cancel", "Zrušit", "Abbrechen"), onclick:() => this.close()}), this.goButton)));
  }
  renderMeasuring(f) {
    f.onsubmit = e => { e.preventDefault(); this.go(); };
    this.list = html("div", {className:"points"}); this.lengths = html("div", {className:"points lengths"});
    this.result = html("p", {role:"status"}); this.goButton = html("button", {className:"primary", textContent:say("Measure", "Změřit", "Messen"), disabled:true});
    const steps = html("output"), show = () => steps.textContent = this.steps().map(v => `${v} %`).join(", ");
    show();
    f.replaceChildren(html("h3", {textContent:`${say("Measure the speed", "Změřit rychlost", "Geschwindigkeit messen")}: ${locoName(this.address)}`}),
      html("p", {textContent:say("Click the destination on the plan. The locomotive goes there and back, each time faster, and Hradlo takes the time on the sections between them.", "Klikněte v plánku na cíl. Lokomotiva pojede tam a zpátky, pokaždé rychleji, a Hradlo změří čas na úsecích mezi nimi.", "Klicken Sie im Gleisplan auf das Ziel. Die Lok fährt hin und zurück, jedes Mal schneller, und Hradlo misst die Zeit auf den Abschnitten dazwischen.")}),
      this.list, this.lengths,
      html("label", {}, html("span", {className:"between"}, say("The highest speed", "Nejvyšší rychlost", "Die höchste Geschwindigkeit"), html("output", {textContent:`${this.speeds.line_speed} %`})), html("input", {type:"range", min:20, max:100, step:5, value:this.speeds.line_speed,
        oninput:e => { this.speeds.line_speed = +e.target.value; e.target.parentElement.querySelector("output").textContent = `${e.target.value} %`; show(); }, onchange:() => this.check()})),
      html("p", {}, say("Measured: ", "Změří se: ", "Gemessen: "), steps), html("p", {textContent:say(`In stations and on switches it goes at most ${this.speeds.station_speed} %, as in its timetable.`, `Ve stanicích a na výhybkách pojede nejvýš ${this.speeds.station_speed} %, jako v jízdním řádu.`, `In Bahnhöfen und auf Weichen fährt sie höchstens ${this.speeds.station_speed} %, wie in ihrem Fahrplan.`)}),
      html("div", {className:"result"}, this.result, html("div", {className:"actions"}, html("button", {type:"button", textContent:say("Cancel", "Zrušit", "Abbrechen"), onclick:() => this.close()}), this.goButton)));
  }
  /// Four speeds up to the highest one
  steps() { return [...new Set([1, 2, 3, 4].map(i => Math.max(10, Math.round(this.speeds.line_speed * i / 20) * 5)))]; }
  /// Lengths of the sections that can be measured: between the start and the destination, without switches
  showLengths() {
    if (!this.measuring) return;
    const way = this.answer ? this.answer.sections.slice(0, -1) : [], all = [...new Set(way)].filter(i => { const {sensor} = plan.sections[i]; return sensor !== null && sensor !== this.from && !plan.switches.some(v => v.sensors.includes(sensor)); });
    if (String(all) === this.lengthKey) return;
    this.lengthKey = String(all); this.inputs = all.map(i => [i, html("input", {type:"number", min:1, max:100000, value:plan.sections[i].length ?? "", ariaLabel:say(`Length in cm, ${plan.sections[i].name || i}`, `Délka v cm, ${plan.sections[i].name || i}`, `Länge in cm, ${plan.sections[i].name || i}`)})]);
    this.lengths.replaceChildren(...(all.length ? [html("p", {textContent:say("Real lengths of the sections, best measured with a tape:", "Skutečné délky úseků, nejlépe změřené metrem:", "Echte Längen der Abschnitte, am besten mit dem Maßband gemessen:")}), ...this.inputs.map(([i, e]) => html("div", {className:"track"}, trackName(plan.sections[i].sensor), e, "cm"))]
      : this.answer ? [html("p", {className:"error", textContent:say("There is no section to measure on this way, choose a more distant track.", "V téhle cestě není úsek, na kterém by se dalo měřit, vyberte vzdálenější kolej.", "Auf diesem Weg gibt es keinen Abschnitt zum Messen, wählen Sie ein weiter entferntes Gleis.")})] : []));
  }
  async startMeasuring() {
    const p = copy(plan);
    for (const [i, e] of this.inputs || []) p.sections[i].length = Math.round(+e.value) > 0 ? Math.round(+e.value) : null;
    const error = JSON.stringify(p) === JSON.stringify(plan) ? null : await savePlan(p);
    if (error) return say("The lengths were not saved: ", "Délky se neuložily: ", "Die Längen wurden nicht gespeichert: ") + error;
    return (await measure({do:"start", journey:this.answer.journey, speeds:this.steps()})).error || null;
  }
  async go() {
    if (!this.answer || this.goButton.disabled) return;
    this.goButton.disabled = true;
    let error = null;
    if (this.measuring) {
      error = await this.startMeasuring();
      if (timetable !== this) return;
      if (error) { toast(error); this.check(); return; }
      this.close(); showTrain(this.address);
      return openSpeeds(this.address);
    }
    try {
      const o = await fetch("/journey", {method:"POST", headers:drivingHeaders(), body:JSON.stringify(this.answer.journey)});
      if (!o.ok) error = capital(await o.text()) + ".";
    } catch { error = say("The program does not respond, the train will not go anywhere.", "Program neodpovídá, vlak nikam nepojede.", "Das Programm antwortet nicht, der Zug fährt nirgendwohin."); }
    if (timetable !== this) return;
    if (error) { toast(error); this.check(); return; }
    const {paused} = state.automation, name = locoName(this.address);
    this.close(); showTrain(this.address);
    if (paused) toast(say(`${name} will leave when you press Continue above.`, `${name} vyjede, až nahoře stisknete Pokračovat.`, `${name} fährt ab, wenn Sie oben auf Weiter drücken.`));
  }
}
function openJourney(address, measuring) {
  if (!plan.locomotives.some(l => !isAutomatic(l.address))) return toast(say("All locomotives already run automatically.", "Všechny lokomotivy už jezdí automaticky.", "Alle Loks fahren bereits automatisch."));
  timetable = new JourneyForm(address, measuring);
}
