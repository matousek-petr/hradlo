"use strict";
// Zoom and movement of the plan: wheel, trackpad, fingers, buttons and the keys + - 0.
// Only the viewBox of the drawing changes, so clicks and the plan editor work at any zoom.

const ZOOM_MAX = 8;
// base = rectangle with the whole plan, k = magnification, x and y = middle of the view
const zoom = {base:[0, 0, 1, 1], k:1, x:0, y:0};
/// The editor can also zoom out, to draw next to the plan
const limitZoom = k => Math.max(editor ? .5 : 1, Math.min(ZOOM_MAX, k));
const planPoint = (x, y) => new DOMPoint(x, y).matrixTransform(canvas.getScreenCTM().inverse());

/// A redrawn plan keeps the zoom
function setView(base) { zoom.base = base; showView(); }
function showView() {
  if (!canvas) return;
  const [bx, by, bw, bh] = zoom.base, k = zoom.k = limitZoom(zoom.k), w = bw / k, h = bh / k;
  const inside = (c, from, whole, part) => {
    const a = from + part / 2, b = from + whole - part / 2;
    return Math.max(Math.min(a, b), Math.min(Math.max(a, b), c));
  };
  zoom.x = inside(zoom.x, bx, bw, w); zoom.y = inside(zoom.y, by, bh, h);
  canvas.setAttribute("viewBox", [zoom.x - w / 2, zoom.y - h / 2, w, h].join(" "));
  $("#plan").classList.toggle("zoomed", k !== 1);
  const home = homeView(), near = (a, b) => Math.abs(a - b) < .5;
  $("#zoomAll").hidden = !!flight || near(home.k * 100, k * 100) && near(home.x, zoom.x) && near(home.y, zoom.y);
  $("#zoomAll").textContent = plan && !editor && currentPanel() ? say("Whole panel", "Celý panel", "Ganze Ansicht") : say("Whole plan", "Celý plán", "Ganzer Plan");
  $("#zoomIn").disabled = k >= ZOOM_MAX; $("#zoomOut").disabled = k <= limitZoom(0);
  showGrid();
}
/// Dots of the editor lie on the grid to which things snap
function showGrid() {
  if (!canvas || !editor || timetable) return;
  const m = canvas.getScreenCTM(), r = canvas.getBoundingClientRect();
  let step = GRID * m.a;
  while (step < 12) step *= 2;
  canvas.style.backgroundSize = `${step}px ${step}px`;
  canvas.style.backgroundPosition = `${m.e - r.x - step / 2}px ${m.f - r.y - step / 2}px`;
}
/// The place at the given point of the screen stays where it is
function zoomBy(factor, clientX, clientY) {
  if (!canvas) return;
  stopFlight();
  const p = planPoint(clientX, clientY), g = limitZoom(zoom.k * factor) / zoom.k;
  zoom.k *= g; zoom.x = p.x - (p.x - zoom.x) / g; zoom.y = p.y - (p.y - zoom.y) / g;
  showView();
}
function zoomMiddle(factor) {
  const r = $("#plan").getBoundingClientRect();
  zoomBy(factor, r.x + r.width / 2, r.y + r.height / 2);
}
function moveView(dx, dy) {
  stopFlight();
  const scale = canvas.getScreenCTM().a;
  zoom.x -= dx / scale; zoom.y -= dy / scale;
  showView();
}
const zoomAll = () => { stopFlight(); Object.assign(zoom, homeView()); showView(); };

// --- the flight to a panel shows which part of the plan it is
let flight = 0;                                      // the next step of it
function stopFlight() {
  cancelAnimationFrame(flight); flight = 0;
  $("#plan").classList.remove("flying");
}
/// Zooms from the view `from` to the usual one. Only the view moves, tracks change their colors at once as
/// always. Until the end a click on the plan does nothing, see `.flying` in panel.css.
function flyHome(from, time) {
  stopFlight();
  const to = homeView(), ratio = to.k / from.k, same = Math.abs(ratio - 1) < .01, began = performance.now();
  if (!canvas || matchMedia("(prefers-reduced-motion:reduce)").matches || same && Math.hypot(to.x - from.x, to.y - from.y) < 1) return zoomAll();
  const step = now => {
    const t = Math.max(0, now - began) / time, eased = t < .5 ? 4 * t ** 3 : 1 - (2 - 2 * t) ** 3 / 2;
    if (editor) return stopFlight();
    if (t >= 1) return zoomAll();
    // the magnification grows evenly and the middle moves with it, so the panel never leaves the view
    const k = from.k * ratio ** eased, part = same ? eased : (1 / from.k - 1 / k) / (1 / from.k - 1 / to.k);
    Object.assign(zoom, {k, x:from.x + (to.x - from.x) * part, y:from.y + (to.y - from.y) * part});
    flight = requestAnimationFrame(step);
    showView();
  };
  $("#plan").classList.add("flying");
  step(began);
}

{
  const area = $("#plan"), fingers = new Map();
  let drag = null, moved = false, gesture = 1;

  area.addEventListener("wheel", e => {
    if (!canvas || Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
    // nothing more to zoom out: let the page scroll
    if (e.deltaY > 0 && zoom.k <= limitZoom(0) && !e.ctrlKey) return;
    e.preventDefault();
    const d = Math.max(-120, Math.min(120, e.deltaY * (e.deltaMode ? 20 : 1)));
    // browsers report a pinch on a trackpad as a wheel with Ctrl and small steps
    zoomBy(Math.exp(-d * (e.ctrlKey ? .01 : .002)), e.clientX, e.clientY);
  }, {passive:false});

  // a pinch on a trackpad in the application window on macOS
  area.addEventListener("gesturestart", e => { e.preventDefault(); gesture = 1; });
  area.addEventListener("gesturechange", e => {
    e.preventDefault();
    if (!fingers.size && canvas) zoomBy(e.scale / gesture, e.clientX, e.clientY);
    gesture = e.scale;
  });

  area.addEventListener("pointerdown", e => {
    moved = false;
    if (!canvas || e.button > 1) return;
    // the editor needs the left button itself, except on an empty place
    const busy = editor && !timetable && (editor.tool !== "select" || editor.drag);
    if (busy && e.button !== 1) return;
    if (e.pointerType === "touch") fingers.set(e.pointerId, [e.clientX, e.clientY]);
    drag = {id:e.pointerId, x:e.clientX, y:e.clientY, on:false};
    // the editor has just redrawn the plan, the touched element is gone
    if (editor) area.setPointerCapture(e.pointerId);
  });
  area.addEventListener("pointermove", e => {
    if (fingers.has(e.pointerId)) {
      const before = [...fingers.values()];
      fingers.set(e.pointerId, [e.clientX, e.clientY]);
      if (fingers.size === 2) {
        const now = [...fingers.values()], size = ([a, b]) => Math.hypot(a[0] - b[0], a[1] - b[1]) || 1;
        const middle = ([a, b]) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2], from = middle(before), to = middle(now);
        moved = true;
        moveView(to[0] - from[0], to[1] - from[1]);
        zoomBy(size(now) / size(before), ...to);
        return;
      }
    }
    // released where this page could not see it
    if (!e.buttons) end(e);
    if (!drag || drag.id !== e.pointerId || zoom.k === 1) return;
    // a small movement is still a click
    if (!drag.on && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 5) return;
    if (!drag.on) { drag.on = moved = true; area.setPointerCapture(e.pointerId); area.classList.add("moving"); }
    moveView(e.clientX - drag.x, e.clientY - drag.y);
    drag.x = e.clientX; drag.y = e.clientY;
  });
  const end = e => {
    fingers.delete(e.pointerId);
    if (drag && drag.id === e.pointerId) { drag = null; area.classList.remove("moving"); }
  };
  // the button may be released anywhere, not only over the plan
  addEventListener("pointerup", end);
  addEventListener("pointercancel", end);
  // moving the plan must not throw the switch under the pointer
  area.addEventListener("click", e => { if (moved) { e.stopPropagation(); e.preventDefault(); moved = false; } }, true);
  // a switch or signal reached by the keyboard has to be visible
  area.addEventListener("focusin", e => {
    if (!e.target.matches(":focus-visible")) return;
    const r = e.target.getBoundingClientRect(), a = area.getBoundingClientRect();
    if (r.x >= a.x && r.right <= a.right && r.y >= a.y && r.bottom <= a.bottom) return;
    const p = planPoint(r.x + r.width / 2, r.y + r.height / 2);
    stopFlight();
    zoom.x = p.x; zoom.y = p.y; showView();
  });
  new ResizeObserver(showGrid).observe(area);

  $("#zoomIn").onclick = () => zoomMiddle(1.4);
  $("#zoomOut").onclick = () => zoomMiddle(1 / 1.4);
  $("#zoomAll").onclick = zoomAll;
  addEventListener("keydown", e => {
    if (e.metaKey || e.ctrlKey || e.altKey || e.target.closest("input,select,textarea,dialog")) return;
    if (e.key === "+" || e.key === "=") zoomMiddle(1.4);
    else if (e.key === "-") zoomMiddle(1 / 1.4);
    else if (e.key === "0") zoomAll();
  });
}
