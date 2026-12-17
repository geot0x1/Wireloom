/* Wireloom interactive viewer. Embedded verbatim by the HTML backend; no dependencies.
 *
 * WLRoute mirrors crates/wl-layout/src/route.rs exactly (anchor choice, automatic routes,
 * re-snapping of hand-drawn routes). Change both together; tests/js_parity.rs checks them.
 */
"use strict";

const WLRoute = (() => {
  const DIRS = { left: [-1, 0], right: [1, 0], up: [0, -1], down: [0, 1] };
  const isH = (d) => d === "left" || d === "right";
  const near = (a, b) => Math.abs(a - b) < 1e-6;

  function center(node) {
    return [node.x + node.w / 2, node.y + node.h / 2];
  }

  /** Index of the anchor that points most directly at `toward`; first wins ties. */
  function chooseAnchor(node, anchors, toward) {
    let best = 0;
    let bestScore = -Infinity;
    anchors.forEach((a, i) => {
      const px = node.x + a[0];
      const py = node.y + a[1];
      const v = DIRS[a[2]];
      const score = v[0] * (toward[0] - px) + v[1] * (toward[1] - py);
      if (score > bestScore) {
        best = i;
        bestScore = score;
      }
    });
    return best;
  }

  /** The anchor side `k` of wire `w` leaves from. */
  function wireAnchor(nodes, w, k) {
    const [n, p] = w.ends[k];
    const node = nodes[n];
    let toward = center(nodes[w.ends[1 - k][0]]);
    // A free end faces the pin it hangs on, not the centre of that pin's node.
    if (node.e) {
      const other = nodes[w.ends[1 - k][0]];
      const o = wireAnchor(nodes, w, 1 - k);
      toward = [other.x + o[0], other.y + o[1]];
    }
    const anchors = node.pins[p];
    return anchors[chooseAnchor(node, anchors, toward)];
  }

  /** Absolute end `k` (0 or 1) of wire `w`: {x, y, dir, stub}. */
  function wireEnd(nodes, w, k) {
    const node = nodes[w.ends[k][0]];
    const a = wireAnchor(nodes, w, k);
    return { x: node.x + a[0], y: node.y + a[1], dir: a[2], stub: a[3] };
  }

  function stubPoint(e) {
    const v = DIRS[e.dir];
    return [e.x + v[0] * e.stub, e.y + v[1] * e.stub];
  }

  function shape(a, b) {
    const ha = isH(a.dir);
    const hb = isH(b.dir);
    if (ha && hb) return a.dir === b.dir ? "CH" : "ZH";
    if (!ha && !hb) return a.dir === b.dir ? "CV" : "ZV";
    return "L";
  }

  function channel(a, b) {
    const sa = stubPoint(a);
    const sb = stubPoint(b);
    switch (shape(a, b)) {
      case "ZH": return (sa[0] + sb[0]) / 2;
      case "ZV": return (sa[1] + sb[1]) / 2;
      case "CH": return a.dir === "right" ? Math.max(sa[0], sb[0]) : Math.min(sa[0], sb[0]);
      case "CV": return a.dir === "down" ? Math.max(sa[1], sb[1]) : Math.min(sa[1], sb[1]);
      default: return 0;
    }
  }

  function autoBends(a, b, lane) {
    const sa = stubPoint(a);
    const sb = stubPoint(b);
    const c = channel(a, b);
    switch (shape(a, b)) {
      case "ZH": return [[c + lane, sa[1]], [c + lane, sb[1]]];
      case "CH": {
        const x = a.dir === "right" ? c + Math.abs(lane) : c - Math.abs(lane);
        return [[x, sa[1]], [x, sb[1]]];
      }
      case "ZV": return [[sa[0], c + lane], [sb[0], c + lane]];
      case "CV": {
        const y = a.dir === "down" ? c + Math.abs(lane) : c - Math.abs(lane);
        return [[sa[0], y], [sb[0], y]];
      }
      default:
        return isH(a.dir) ? [[sb[0], sa[1]]] : [[sa[0], sb[1]]];
    }
  }

  /** Re-attach hand-drawn bends to moved ends, or null if axis parity no longer fits. */
  function resnap(a, b, bends) {
    const n = bends.length;
    if (n === 0) return null;
    const firstH = isH(a.dir);
    const lastH = n % 2 === 0 ? firstH : !firstH;
    if (lastH !== isH(b.dir)) return null;
    const sa = stubPoint(a);
    const sb = stubPoint(b);
    const out = bends.map((p) => [p[0], p[1]]);
    if (firstH) out[0][1] = sa[1]; else out[0][0] = sa[0];
    if (lastH) out[n - 1][1] = sb[1]; else out[n - 1][0] = sb[0];
    return out;
  }

  function simplify(pts) {
    const out = [];
    for (const p of pts) {
      const q = out[out.length - 1];
      if (q && near(q[0], p[0]) && near(q[1], p[1])) continue;
      if (out.length >= 2) {
        const a = out[out.length - 2];
        const b = out[out.length - 1];
        const collinear = (near(a[0], b[0]) && near(b[0], p[0])) || (near(a[1], b[1]) && near(b[1], p[1]));
        if (collinear) out.pop();
      }
      out.push(p);
    }
    return out;
  }

  function polyline(a, b, bends) {
    return simplify([[a.x, a.y], stubPoint(a), ...bends, stubPoint(b), [b.x, b.y]]);
  }

  const HOP_R = 4;

  /** SVG path through `pts` with rounded corners; mirrors `path_data_hops` in svg.rs. `hops[k]`
   *  lists the x of each crossing on segment k, which is horizontal. */
  function pathData(pts, radius, hops) {
    const num = (v) => String(Math.round(v * 100) / 100);
    const at = (p) => num(p[0]) + "," + num(p[1]);
    const len = (a, b) => Math.abs(b[0] - a[0]) + Math.abs(b[1] - a[1]);
    if (!pts.length) return "";
    let d = "M" + at(pts[0]);
    const hop = (k) => {
      const list = hops && hops[k];
      if (!list || !list.length) return;
      const [a, b] = [pts[k], pts[k + 1]];
      const right = b[0] > a[0];
      const xs = list.slice().sort((p, q) => p - q);
      if (!right) xs.reverse();
      for (const x of xs) {
        const [x0, x1] = right ? [x - HOP_R, x + HOP_R] : [x + HOP_R, x - HOP_R];
        d += "L" + num(x0) + "," + num(a[1]) + "A" + num(HOP_R) + " " + num(HOP_R) + " 0 0 " + (right ? 1 : 0) + " " + num(x1) + "," + num(a[1]);
      }
    };
    for (let i = 1; i + 1 < pts.length; i++) {
      hop(i - 1);
      const [a, p, b] = [pts[i - 1], pts[i], pts[i + 1]];
      const before = len(a, p);
      const after = len(p, b);
      const r = Math.min(radius, i === 1 ? before : before / 2, i + 2 === pts.length ? after : after / 2);
      if (radius <= 0) {
        d += "L" + at(p);
        continue;
      }
      const toward = (q, l) => {
        const t = l > 0 ? r / l : 0;
        return [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
      };
      d += "L" + at(toward(a, before)) + "Q" + at(p) + " " + at(toward(b, after));
    }
    if (pts.length > 1) {
      hop(pts.length - 2);
      d += "L" + at(pts[pts.length - 1]);
    }
    return d;
  }

  /** Where each wire hops over the others; mirrors `wire_hops` in decor.rs. `routes` holds the
   *  points of every wire. */
  function wireHops(model, routes) {
    return model.wires.map((w, i) => {
      const pts = routes[i];
      const segs = Math.max(pts.length - 1, 0);
      const out = Array.from({ length: segs }, () => []);
      if (w.r > 100) return out; // a curve has no straight run to hop on
      const corner = w.r || 0;
      for (let k = 0; k < segs; k++) {
        const [a, b] = [pts[k], pts[k + 1]];
        if (Math.abs(a[1] - b[1]) > 1e-6) continue;
        const lo = Math.min(a[0], b[0]);
        const hi = Math.max(a[0], b[0]);
        const m = HOP_R + 2;
        const from = lo + m + (k > 0 ? corner : 0);
        const to = hi - m - (k + 1 < segs ? corner : 0);
        const xs = [];
        model.wires.forEach((o, j) => {
          if (j === i || o.net === w.net || (o.py || 0) !== (w.py || 0)) return;
          const q = routes[j];
          for (let t = 0; t + 1 < q.length; t++) {
            if (Math.abs(q[t][0] - q[t + 1][0]) > 1e-6) continue;
            const y0 = Math.min(q[t][1], q[t + 1][1]);
            const y1 = Math.max(q[t][1], q[t + 1][1]);
            const x = q[t][0];
            if (x > from && x < to && a[1] > y0 + 0.5 && a[1] < y1 - 0.5) xs.push(x);
          }
        });
        xs.sort((p, q) => p - q);
        const kept = [];
        for (const x of xs) if (!kept.length || x - kept[kept.length - 1] >= 2 * HOP_R + 2) kept.push(x);
        out[k] = kept;
      }
      return out;
    });
  }

  /** Rail, drops, joints and label of a bus; mirrors `bus_geometry` in wl-layout. */
  function busGeometry(nodes, bus) {
    const v = DIRS[bus.dir];
    const horizontalRail = !isH(bus.dir);
    const pins = bus.members.map(([n, p]) => {
      const node = nodes[n];
      const a = node.pins[p].find((x) => x[2] === bus.dir) || node.pins[p][0];
      const pos = [node.x + a[0], node.y + a[1]];
      return [pos, [pos[0] + v[0] * a[3], pos[1] + v[1] * a[3]]];
    });
    const tips = pins.map(([, tip]) => (horizontalRail ? tip[1] : tip[0]));
    const rail = v[0] + v[1] < 0 ? Math.min(...tips) : Math.max(...tips);
    const along = (p) => (horizontalRail ? p[0] : p[1]);
    const at = (a, r) => (horizontalRail ? [a, r] : [r, a]);
    const lo = Math.min(...pins.map(([p]) => along(p)));
    const hi = Math.max(...pins.map(([p]) => along(p)));
    const label = {
      up: [at(lo, rail - 5), "start"],
      down: [at(lo, rail + 13), "start"],
      left: [at(lo - 6, rail - 5), "end"],
      right: [at(lo - 6, rail + 5), "start"],
    }[bus.dir];
    return {
      rail: [at(lo, rail), at(hi, rail)],
      drops: pins.map(([p]) => [p, at(along(p), rail)]),
      joints: pins.map(([p]) => along(p)).map((a) => a > lo && a < hi),
      label,
    };
  }

  function busPath(g) {
    const num = (v) => String(Math.round(v * 100) / 100);
    const at = (p) => num(p[0]) + "," + num(p[1]);
    let d = "M" + at(g.rail[0]) + "L" + at(g.rail[1]);
    for (const [a, b] of g.drops) d += "M" + at(a) + "L" + at(b);
    return d;
  }

  /** Bends of a wire that runs beside `primary`; mirrors `pair_bends` in route.rs. */
  function pairBends(primary, gap, side) {
    const n = primary.length;
    if (n < 3) return [];
    const by = gap * side;
    const normal = (k) => {
      const [a, b] = [primary[k], primary[k + 1]];
      const len = Math.abs(b[0] - a[0]) + Math.abs(b[1] - a[1]);
      return len === 0 ? [0, 0] : [(b[1] - a[1]) / len, -(b[0] - a[0]) / len];
    };
    const out = [];
    for (let i = 1; i < n - 1; i++) {
      const [before, after] = [normal(i - 1), normal(i)];
      const [v, h] = near(primary[i - 1][0], primary[i][0]) ? [before, after] : [after, before];
      out.push([primary[i][0] + v[0] * by, primary[i][1] + h[1] * by]);
    }
    return out;
  }

  /** 1 when `p` is on the left of the wire's first segment (or on it), else -1. */
  function sideOf(primary, p) {
    const [a, b] = [primary[0], primary[1]];
    const len = Math.abs(b[0] - a[0]) + Math.abs(b[1] - a[1]);
    if (len === 0) return 1;
    const [nx, ny] = [(b[1] - a[1]) / len, -(b[0] - a[0]) / len];
    return (p[0] - a[0]) * nx + (p[1] - a[1]) * ny >= -1e-9 ? 1 : -1;
  }

  /** `[x, y, w, h]` of every frame; mirrors `frame_rects` in decor.rs. */
  function frameRects(model) {
    const out = [];
    for (const f of model.frames || []) {
      const boxes = [
        ...f.n.map((i) => model.nodes[i]).map((n) => [n.x, n.y, n.w, n.h]),
        ...f.t.map((i) => model.notes[i]).map((n) => [n.x, n.y, n.w, n.h]),
        ...f.f.map((i) => out[i]),
      ];
      let x0 = 0;
      let y0 = 0;
      let x1 = 0;
      let y1 = 0;
      if (boxes.length) {
        x0 = Math.min(...boxes.map((b) => b[0]));
        y0 = Math.min(...boxes.map((b) => b[1]));
        x1 = Math.max(...boxes.map((b) => b[0] + b[2]));
        y1 = Math.max(...boxes.map((b) => b[1] + b[3]));
      }
      const x = x0 - f.pad;
      const y = y0 - f.pad - f.above;
      out.push([x, y, Math.max(x1 + f.pad - x, f.across), y1 + f.pad + f.below - y]);
    }
    return out;
  }

  function edgePoint(r, toward) {
    const cx = r[0] + r[2] / 2;
    const cy = r[1] + r[3] / 2;
    const dx = toward[0] - cx;
    const dy = toward[1] - cy;
    const reach = (half, d) => (d === 0 ? 1 : half / Math.abs(d));
    const t = Math.min(reach(r[2] / 2, dx), reach(r[3] / 2, dy), 1);
    return [cx + dx * t, cy + dy * t];
  }

  /** `[x1, y1, x2, y2]` of every leader line, in the order of `model.leaders`. */
  function leaderEnds(model) {
    const frames = frameRects(model);
    const box = (n) => [n.x, n.y, n.w, n.h];
    const centre = (r) => [r[0] + r[2] / 2, r[1] + r[3] / 2];
    return (model.leaders || []).map(([note, kind, i]) => {
      const from = box(model.notes[note]);
      const to = kind === 0 ? box(model.nodes[i]) : frames[i];
      return [...edgePoint(from, centre(to)), ...edgePoint(to, centre(from))];
    });
  }

  /** Midpoint of the longest segment and whether that segment is horizontal. */
  function labelPoint(pts) {
    let best = null;
    for (let i = 0; i + 1 < pts.length; i++) {
      const p = pts[i];
      const q = pts[i + 1];
      const len = Math.abs(q[0] - p[0]) + Math.abs(q[1] - p[1]);
      if (!best || len > best.len) best = { p, q, len };
    }
    if (!best) return null;
    return { x: (best.p[0] + best.q[0]) / 2, y: (best.p[1] + best.q[1]) / 2, horizontal: near(best.p[1], best.q[1]) };
  }

  /** Point at `frac` of the route length and whether its segment is horizontal. */
  function pointAt(pts, frac) {
    const len = (i) => Math.abs(pts[i + 1][0] - pts[i][0]) + Math.abs(pts[i + 1][1] - pts[i][1]);
    let left = 0;
    for (let i = 0; i + 1 < pts.length; i++) left += len(i);
    left *= frac;
    for (let i = 0; i + 1 < pts.length; i++) {
      const l = len(i);
      if (left <= l || i + 2 === pts.length) {
        const t = l > 0 ? Math.min(left / l, 1) : 0;
        const p = pts[i];
        const q = pts[i + 1];
        return { x: p[0] + (q[0] - p[0]) * t, y: p[1] + (q[1] - p[1]) * t, horizontal: near(p[1], q[1]) };
      }
      left -= l;
    }
    return null;
  }

  /**
   * Where label `k` of wire `w` goes on route `pts`: {x, y, horizontal, flip}. A saved position
   * (`w.labels[k]`) beats the script's `labelAt`, which beats the automatic spot. Mirrors
   * `wire_label_spots` in svg.rs.
   */
  function labelSpot(pts, w, k) {
    const saved = w.labels && w.labels[k];
    if (saved) {
      const p = pointAt(pts, saved.at);
      return p && { ...p, flip: !!saved.flip };
    }
    const p = w.labelAt ? pointAt(pts, w.labelAt[k]) : labelPoint(pts);
    return p && { ...p, flip: false };
  }

  /** Nearest point of the route to `p`: {frac, x, y, horizontal, dist}; frac counts like `pointAt`. */
  function nearestOnRoute(pts, p) {
    const len = (i) => Math.abs(pts[i + 1][0] - pts[i][0]) + Math.abs(pts[i + 1][1] - pts[i][1]);
    let total = 0;
    for (let i = 0; i + 1 < pts.length; i++) total += len(i);
    let best = null;
    let before = 0;
    for (let i = 0; i + 1 < pts.length; i++) {
      const [a, b] = [pts[i], pts[i + 1]];
      const dx = b[0] - a[0];
      const dy = b[1] - a[1];
      const l2 = dx * dx + dy * dy;
      const t = l2 === 0 ? 0 : Math.max(0, Math.min(1, ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2));
      const q = [a[0] + dx * t, a[1] + dy * t];
      const dist = Math.hypot(p[0] - q[0], p[1] - q[1]);
      if (!best || dist < best.dist) {
        best = { frac: total > 0 ? (before + len(i) * t) / total : 0, x: q[0], y: q[1], horizontal: near(a[1], b[1]), dist, p };
      }
      before += len(i);
    }
    return best;
  }

  /** Routes wire `w` against `nodes`. Updates w.manual (re-snapped or dropped). A wire with
   *  `follow` runs beside that wire of `wires`. */
  function routeWire(nodes, w, wires) {
    const a = wireEnd(nodes, w, 0);
    const b = wireEnd(nodes, w, 1);
    if (w.follow !== undefined && wires) {
      const first = wires[w.follow];
      const pts = routeWire(nodes, first, wires).points;
      const reversed = w.ends[0][0] === first.ends[1][0] && w.ends[0][0] !== first.ends[0][0];
      const start = reversed ? [b.x, b.y] : [a.x, a.y];
      let side = pairBends(pts, w.gap, sideOf(pts, start));
      if (reversed) side.reverse();
      const fit = resnap(a, b, side) || autoBends(a, b, 0);
      w.manual = null;
      return { a, b, bends: fit, points: polyline(a, b, fit) };
    }
    let bends = w.manual ? resnap(a, b, w.manual) : null;
    w.manual = bends;
    if (!bends) bends = autoBends(a, b, w.lane);
    return { a, b, bends, points: polyline(a, b, bends) };
  }

  return { isH, chooseAnchor, wireEnd, stubPoint, autoBends, resnap, polyline, labelPoint, pointAt, labelSpot, nearestOnRoute, routeWire, pathData, frameRects, leaderEnds, wireHops, busGeometry, busPath, pairBends };
})();

if (typeof document === "undefined") {
  // Loaded by Node for the Rust/JS parity test.
  module.exports = WLRoute;
} else {
  (function viewer() {
    const model = JSON.parse(document.getElementById("wl-model").textContent);
    // Every pin, node origin and bend lies on this grid, so snapping keeps wires straight.
    const GRID = model.grid;
    const svg = document.getElementById("wl-svg");
    const status = document.getElementById("wl-status");
    const saveBtn = document.getElementById("wl-save");
    const snap = (v) => Math.round(v / GRID) * GRID;
    const fmt = (v) => String(Math.round(v * 100) / 100);

    const byIdx = (sel) => {
      const out = [];
      svg.querySelectorAll(sel).forEach((el) => { out[Number(el.dataset.idx)] = el; });
      return out;
    };
    // Backdrop parts live in their own layer, so look for nodes in both.
    const nodeEls = byIdx(".node");
    const wireEls = byIdx("#wl-wires > .wire");
    const noteEls = byIdx("#wl-notes > .note");
    const titleEl = document.getElementById("wl-title");

    const wiresOf = model.nodes.map(() => []);
    model.wires.forEach((w, i) => {
      wiresOf[w.ends[0][0]].push(i);
      if (w.ends[1][0] !== w.ends[0][0]) wiresOf[w.ends[1][0]].push(i);
    });
    // A paired wire is drawn again whenever the wire it follows is.
    const followers = model.wires.map(() => []);
    model.wires.forEach((w, i) => {
      if (w.follow !== undefined) followers[w.follow].push(i);
    });

    // ── wire drawing ──
    function drawWire(i) {
      const w = model.wires[i];
      const r = WLRoute.routeWire(model.nodes, w, model.wires);
      const g = wireEls[i];
      const pts = r.points.map((p) => fmt(p[0]) + "," + fmt(p[1])).join(" ");
      g.querySelectorAll("polyline").forEach((pl) => pl.setAttribute("points", pts));
      // Rounded wires are paths; the arrowhead inside a marker has no `w-` class.
      if (w.r !== undefined) g.querySelectorAll('path[class^="w-"]').forEach((p) => p.setAttribute("d", WLRoute.pathData(r.points, w.r)));
      g.querySelectorAll(".w-label").forEach((label, k) => {
        const lp = WLRoute.labelSpot(r.points, w, k);
        if (!lp) return;
        if (label.classList.contains("w-tag")) {
          label.setAttribute("transform", `translate(${fmt(lp.x)},${fmt(lp.y)})${lp.horizontal ? "" : " rotate(-90)"}`);
          return;
        }
        // `flip` writes the label on the other side of the wire.
        const beside = !lp.horizontal && model.upright;
        label.setAttribute("x", fmt(beside ? (lp.flip ? lp.x - 5 : lp.x + 5) : lp.x));
        label.setAttribute("y", fmt(beside ? lp.y + 3 : lp.flip ? lp.y + 12 : lp.y - 4));
        label.style.textAnchor = beside ? (lp.flip ? "end" : "start") : "";
        if (lp.horizontal || model.upright) label.removeAttribute("transform");
        else label.setAttribute("transform", `rotate(-90 ${fmt(lp.x)} ${fmt(lp.y)})`);
      });
      followers[i].forEach(drawWire);
      return r;
    }

    // ── frames and leader lines follow what they belong to ──
    const frameEls = byIdx("#wl-frames > .frame");
    const leaderEls = Array.from(svg.querySelectorAll("#wl-leaders > .leader"));
    const busEls = byIdx("#wl-buses > .bus");
    function drawBuses() {
      (model.buses || []).forEach((bus, i) => {
        const g = WLRoute.busGeometry(model.nodes, bus);
        busEls[i].querySelectorAll("path").forEach((p) => p.setAttribute("d", WLRoute.busPath(g)));
        busEls[i].querySelectorAll(".b-joint").forEach((c, k) => {
          c.setAttribute("cx", fmt(g.drops[k][1][0]));
          c.setAttribute("cy", fmt(g.drops[k][1][1]));
          c.classList.toggle("off", !g.joints[k]);
        });
        const label = busEls[i].querySelector(".b-label");
        if (label) {
          label.setAttribute("x", fmt(g.label[0][0]));
          label.setAttribute("y", fmt(g.label[0][1]));
          label.style.textAnchor = g.label[1];
        }
      });
    }
    /** `wire_crossings hop`: every wire is drawn again, since any of them may cross another. */
    function drawHops() {
      const routes = model.wires.map((w) => WLRoute.routeWire(model.nodes, w, model.wires).points);
      const hops = WLRoute.wireHops(model, routes);
      model.wires.forEach((w, i) => {
        const d = WLRoute.pathData(routes[i], w.r, hops[i]);
        wireEls[i].querySelectorAll('path[class^="w-"]').forEach((p) => p.setAttribute("d", d));
      });
    }
    function drawDecor() {
      drawBuses();
      if (model.hop) drawHops();
      WLRoute.frameRects(model).forEach(([x, y, w, h], i) => {
        const rect = frameEls[i].querySelector("rect");
        [["x", x], ["y", y], ["width", w], ["height", h]].forEach(([k, v]) => rect.setAttribute(k, fmt(v)));
        const text = frameEls[i].querySelector("text");
        if (!text) return;
        text.setAttribute("x", fmt(x + 8));
        text.setAttribute("y", fmt(model.frames[i].below ? y + h - 8 : y + 16));
      });
      WLRoute.leaderEnds(model).forEach((ends, i) => {
        ["x1", "y1", "x2", "y2"].forEach((k, j) => leaderEls[i].setAttribute(k, fmt(ends[j])));
      });
    }

    // ── coordinates, pan & zoom ──
    const vb = (() => {
      const v = svg.getAttribute("viewBox").split(/\s+/).map(Number);
      return { x: v[0], y: v[1], w: v[2], h: v[3] };
    })();
    const applyViewBox = () => svg.setAttribute("viewBox", `${vb.x} ${vb.y} ${vb.w} ${vb.h}`);
    function toSvg(e) {
      const pt = svg.createSVGPoint();
      pt.x = e.clientX;
      pt.y = e.clientY;
      const p = pt.matrixTransform(svg.getScreenCTM().inverse());
      return [p.x, p.y];
    }
    const unitsPerPx = () => 1 / svg.getScreenCTM().a;

    function setView(x, y, w, h) {
      Object.assign(vb, { x, y, w, h });
      applyViewBox();
    }
    function fit() {
      const b = svg.getBBox();
      setView(b.x - 20, b.y - 20, b.width + 40, b.height + 40);
    }
    function showSheet() {
      setView(-10, -10, model.sheet[0] + 20, model.sheet[1] + 20);
    }

    svg.addEventListener("wheel", (e) => {
      e.preventDefault();
      const f = Math.exp(Math.max(-1, Math.min(1, e.deltaY * 0.0015)));
      const nw = vb.w * f;
      if (nw < 50 || nw > 50000) return;
      const [px, py] = toSvg(e);
      setView(px - (px - vb.x) * f, py - (py - vb.y) * f, nw, vb.h * f);
    }, { passive: false });

    // ── dirty tracking ──
    let changes = 0;
    function markDirty() {
      changes++;
      saveBtn.classList.add("dirty");
      status.textContent = `${changes} unsaved change${changes === 1 ? "" : "s"}`;
    }
    function markClean(msg) {
      changes = 0;
      saveBtn.classList.remove("dirty");
      status.textContent = msg;
    }
    window.addEventListener("beforeunload", (e) => {
      if (changes > 0) {
        e.preventDefault();
        e.returnValue = "";
      }
    });

    // ── dragging ──
    let drag = null;

    function itemDrag(el, p) {
      if (el === titleEl) return { kind: "title", item: model.title, el, p0: p, x0: model.title[0], y0: model.title[1] };
      if (el.classList.contains("note")) {
        const n = model.notes[Number(el.dataset.idx)];
        return { kind: "note", item: n, el, p0: p, x0: n.x, y0: n.y };
      }
      const i = Number(el.dataset.idx);
      const n = model.nodes[i];
      return { kind: "node", idx: i, item: n, el, p0: p, x0: n.x, y0: n.y };
    }

    /** Moves the rest of a module instance by (dx, dy), with the routes inside it. */
    function moveGroup(d, dx, dy) {
      const g = d.item.g;
      const shift = (item, el) => {
        if (item === d.item || item.g !== g) return;
        item.x += dx;
        item.y += dy;
        el.setAttribute("transform", `translate(${fmt(item.x)},${fmt(item.y)})`);
      };
      model.nodes.forEach((n, i) => shift(n, nodeEls[i]));
      model.notes.forEach((n, i) => shift(n, noteEls[i]));
      model.wires.forEach((w) => {
        if (w.manual && model.nodes[w.ends[0][0]].g === g && model.nodes[w.ends[1][0]].g === g) {
          w.manual = w.manual.map((q) => [q[0] + dx, q[1] + dy]);
        }
      });
      model.wires.forEach((w, i) => {
        if (model.nodes[w.ends[0][0]].g === g || model.nodes[w.ends[1][0]].g === g) drawWire(i);
      });
    }

    function moveItem(d, p, alone) {
      const x = snap(d.x0 + p[0] - d.p0[0]);
      const y = snap(d.y0 + p[1] - d.p0[1]);
      const cur = d.kind === "title" ? d.item : [d.item.x, d.item.y];
      if (cur[0] === x && cur[1] === y) return;
      const dx = x - cur[0];
      const dy = y - cur[1];
      if (d.kind === "title") {
        d.item[0] = x;
        d.item[1] = y;
      } else {
        d.item.x = x;
        d.item.y = y;
      }
      d.el.setAttribute("transform", `translate(${fmt(x)},${fmt(y)})`);
      if (d.kind === "title") {
        // The other sheets' title blocks follow the first.
        const step = (model.sheet[1] - Number(svg.dataset.sheet.split(" ")[1])) / Math.max(model.pages - 1, 1);
        svg.querySelectorAll(".title-copy").forEach((el) => {
          el.setAttribute("transform", `translate(${fmt(x)},${fmt(y + step * Number(el.dataset.page))})`);
        });
      }
      d.moved = true;
      if (d.item.g !== undefined && !alone) moveGroup(d, dx, dy);
      else if (d.kind === "node") wiresOf[d.idx].forEach(drawWire);
    }

    function distToSegment(p, a, b) {
      const dx = b[0] - a[0];
      const dy = b[1] - a[1];
      const len2 = dx * dx + dy * dy;
      const t = len2 === 0 ? 0 : Math.max(0, Math.min(1, ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2));
      return Math.hypot(p[0] - (a[0] + t * dx), p[1] - (a[1] + t * dy));
    }

    const isKnot = (n) => nodeEls[n].classList.contains("splice");

    /**
     * Start dragging the knot a wire runs into, if p is on the wire's segment that touches the
     * knot. The segment moves sideways and takes the knot with it, so the wire meets the others
     * at another point; every wire on the knot follows.
     */
    function knotDrag(i, p) {
      const w = model.wires[i];
      const k = [0, 1].find((e) => isKnot(w.ends[e][0]));
      if (k === undefined) return null;
      const pts = WLRoute.routeWire(model.nodes, w).points;
      if (pts.length < 2) return null;
      let best = null;
      for (let j = 0; j + 1 < pts.length; j++) {
        const dist = distToSegment(p, pts[j], pts[j + 1]);
        if (!best || dist < best.dist) best = { j, dist };
      }
      const last = k === 0 ? 0 : pts.length - 2;
      if (best.j !== last || best.dist > 10 * unitsPerPx()) return null;
      const [a, b] = [pts[last], pts[last + 1]];
      const node = w.ends[k][0];
      const n = model.nodes[node];
      wireEls[i].classList.add("active");
      nodeEls[node].classList.add("dragging");
      // A horizontal segment slides up and down; a vertical one left and right.
      return { kind: "knot", idx: node, wire: i, el: nodeEls[node], vertical: a[1] === b[1], p0: p, x0: n.x, y0: n.y };
    }

    function moveKnot(d, p) {
      const n = model.nodes[d.idx];
      const x = d.vertical ? n.x : snap(d.x0 + p[0] - d.p0[0]);
      const y = d.vertical ? snap(d.y0 + p[1] - d.p0[1]) : n.y;
      if (x === n.x && y === n.y) return;
      n.x = x;
      n.y = y;
      d.el.setAttribute("transform", `translate(${fmt(x)},${fmt(y)})`);
      wiresOf[d.idx].forEach(drawWire);
      d.moved = true;
    }

    /** Start dragging the interior wire segment nearest to p, if one is close enough. */
    function segmentDrag(i, p) {
      const w = model.wires[i];
      const r = WLRoute.routeWire(model.nodes, w);
      const bends = r.bends.map((q) => [q[0], q[1]]);
      let best = null;
      for (let k = 0; k + 1 < bends.length; k++) {
        const dist = distToSegment(p, bends[k], bends[k + 1]);
        if (!best || dist < best.dist) best = { k, dist };
      }
      if (!best || best.dist > 10 * unitsPerPx()) {
        status.textContent = bends.length < 2
          ? "This wire has no movable segment (a corner route); move a part, or a wire's knot end, instead."
          : "Grab the wire on one of its middle segments, or by the segment at its knot, to move it.";
        return null;
      }
      // Segment j = k + 1 counted from the first stub; segments alternate axis from end A's exit axis.
      const horizontal = WLRoute.isH(r.a.dir) === ((best.k + 1) % 2 === 0);
      wireEls[i].classList.add("active");
      return { kind: "segment", idx: i, k: best.k, horizontal, bends, p0: p, orig: bends.map((q) => q.slice()) };
    }

    function moveSegment(d, p) {
      const { k, bends, orig } = d;
      if (d.horizontal) {
        const y = snap(orig[k][1] + p[1] - d.p0[1]);
        if (y === bends[k][1]) return;
        bends[k][1] = y;
        bends[k + 1][1] = y;
      } else {
        const x = snap(orig[k][0] + p[0] - d.p0[0]);
        if (x === bends[k][0]) return;
        bends[k][0] = x;
        bends[k + 1][0] = x;
      }
      model.wires[d.idx].manual = bends.map((q) => q.slice());
      drawWire(d.idx);
      d.moved = true;
    }

    /**
     * Start dragging a wire label. It slides along the route (to the nearest point of it) and
     * sits on whichever side of the wire the pointer is on.
     */
    function labelDrag(el, p) {
      const wireEl = el.closest(".wire");
      const idx = Number(wireEl.dataset.idx);
      const k = Array.from(wireEl.querySelectorAll(".w-label")).indexOf(el);
      el.classList.add("dragging");
      wireEl.classList.add("labelling");
      return { kind: "label", idx, k, el, wireEl, p0: p };
    }

    function moveLabel(d, p) {
      const w = model.wires[d.idx];
      const pts = WLRoute.routeWire(model.nodes, w).points;
      const near = WLRoute.nearestOnRoute(pts, p);
      if (!near) return;
      // Which side of the run the pointer is on; close to the wire, keep the current side.
      const prev = w.labels && w.labels[d.k];
      const keep = prev ? !!prev.flip : false;
      const off = near.horizontal ? p[1] - near.y : p[0] - near.x;
      const dead = 3 * unitsPerPx();
      // Side +1 is below a horizontal run and right of a vertical one.
      const far = Math.abs(off) <= dead ? null : off > 0;
      const flip = far === null ? keep : near.horizontal || !model.upright ? far : !far;
      const at = Math.round(near.frac * 1000) / 1000;
      if (prev && prev.at === at && !!prev.flip === flip) return;
      if (!w.labels) w.labels = [];
      while (w.labels.length < d.k) w.labels.push(null);
      w.labels[d.k] = flip ? { at, flip: true } : { at };
      drawWire(d.idx);
      d.moved = true;
    }

    svg.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 && e.button !== 1) return;
      const p = toSvg(e);
      const item = e.button === 0 && e.target.closest(".node, .note, .title-block");
      const label = e.button === 0 && !item && e.target.closest(".w-label");
      const wire = e.button === 0 && !item && !label && e.target.closest(".wire");
      if (label) {
        drag = labelDrag(label, p);
      } else if (item) {
        drag = itemDrag(item, p);
        item.classList.add("dragging");
      } else if (wire) {
        const i = Number(wire.dataset.idx);
        drag = knotDrag(i, p) || segmentDrag(i, p);
        if (!drag) return;
      } else {
        drag = { kind: "pan", c0: [e.clientX, e.clientY], v0: { ...vb }, k: unitsPerPx() };
        svg.classList.add("panning");
      }
      svg.setPointerCapture(e.pointerId);
      e.preventDefault();
    });

    svg.addEventListener("pointermove", (e) => {
      if (!drag) return;
      if (drag.kind === "pan") {
        setView(drag.v0.x - (e.clientX - drag.c0[0]) * drag.k, drag.v0.y - (e.clientY - drag.c0[1]) * drag.k, vb.w, vb.h);
        return;
      }
      const p = toSvg(e);
      if (drag.kind === "segment") moveSegment(drag, p);
      else if (drag.kind === "label") moveLabel(drag, p);
      else if (drag.kind === "knot") moveKnot(drag, p);
      else moveItem(drag, p, e.altKey);
      drawDecor();
    });

    function endDrag() {
      if (!drag) return;
      if (drag.el) drag.el.classList.remove("dragging");
      if (drag.kind === "segment") wireEls[drag.idx].classList.remove("active");
      if (drag.kind === "label") drag.wireEl.classList.remove("labelling");
      if (drag.kind === "knot") wireEls[drag.wire].classList.remove("active");
      svg.classList.remove("panning");
      if (drag.moved) markDirty();
      drag = null;
    }
    svg.addEventListener("pointerup", endDrag);
    svg.addEventListener("pointercancel", endDrag);

    svg.addEventListener("dblclick", (e) => {
      const wire = e.target.closest(".wire");
      if (!wire) return;
      // A double click on a label puts it back where the script or the compiler would.
      const label = e.target.closest(".w-label");
      if (label) {
        const i = Number(wire.dataset.idx);
        const k = Array.from(wire.querySelectorAll(".w-label")).indexOf(label);
        const w = model.wires[i];
        if (w.labels && w.labels[k]) {
          w.labels[k] = null;
          drawWire(i);
          markDirty();
        }
        return;
      }
      const w = model.wires[Number(wire.dataset.idx)];
      if (!w.manual) return;
      w.manual = null;
      drawWire(Number(wire.dataset.idx));
      drawDecor();
      markDirty();
    });

    // ── layout file ──
    function sortedObject(entries) {
      entries.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
      return Object.fromEntries(entries);
    }
    /** Saved label positions without trailing automatic ones; `[]` when all are automatic. */
    function trimLabels(labels) {
      const out = (labels || []).map((l) => (l ? (l.flip ? { at: l.at, flip: true } : { at: l.at }) : null));
      while (out.length && !out[out.length - 1]) out.pop();
      return out;
    }
    function layoutJson() {
      const out = {
        schema: model.schema,
        nodes: sortedObject(model.nodes.map((n) => [n.id, { x: n.x, y: n.y - (n.py || 0) }])),
        wires: sortedObject(model.wires.filter((w) => w.manual).map((w) => [w.id, { ends: w.paths, bends: w.manual.map((q) => [q[0], q[1] - (w.py || 0)]) }])),
        notes: sortedObject(model.notes.map((n) => [n.id, { x: n.x, y: n.y - (n.py || 0) }])),
      };
      const labels = model.wires
        .map((w) => [w.id, trimLabels(w.labels)])
        .filter(([, l]) => l.length);
      if (labels.length) out.label_pos = sortedObject(labels);
      if (model.title) out.title_block = { x: model.title[0], y: model.title[1] };
      return JSON.stringify(out, null, 2) + "\n";
    }

    async function save() {
      const text = layoutJson();
      if (window.showSaveFilePicker) {
        try {
          const handle = await window.showSaveFilePicker({
            suggestedName: model.file,
            types: [{ description: "Wireloom layout", accept: { "application/json": [".json"] } }],
          });
          const writable = await handle.createWritable();
          await writable.write(text);
          await writable.close();
          markClean(`Saved ${handle.name}`);
          return;
        } catch (err) {
          if (err && err.name === "AbortError") return;
          // Fall through to a plain download.
        }
      }
      const a = document.createElement("a");
      a.href = URL.createObjectURL(new Blob([text], { type: "application/json" }));
      a.download = model.file;
      document.body.appendChild(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(a.href), 1000);
      markClean(`Downloaded ${model.file}. Put it next to the .wl file and rebuild.`);
    }

    // ── toolbar, keys, print ──
    saveBtn.addEventListener("click", save);
    document.getElementById("wl-fit").addEventListener("click", fit);
    document.getElementById("wl-sheet").addEventListener("click", showSheet);
    document.getElementById("wl-print").addEventListener("click", () => window.print());
    document.addEventListener("keydown", (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        save();
      } else if (!e.ctrlKey && !e.metaKey && !e.altKey) {
        if (e.key === "f" || e.key === "F") fit();
        if (e.key === "s" || e.key === "S") showSheet();
      }
    });
    let beforePrint = null;
    window.addEventListener("beforeprint", () => {
      beforePrint = { ...vb };
      setView(0, 0, model.sheet[0], model.sheet[1]);
      // Stacked sheets print one to a page.
      if (model.pages > 1) document.documentElement.style.setProperty("--pages", model.pages);
    });
    window.addEventListener("afterprint", () => {
      if (beforePrint) setView(beforePrint.x, beforePrint.y, beforePrint.w, beforePrint.h);
    });

    // Self-check: the compiler and this viewer must route identically.
    const checked = model.wires.map((w) => WLRoute.routeWire(model.nodes, { ...w, manual: w.manual && w.manual.map((q) => q.slice()) }, model.wires));
    const checkedHops = model.hop ? WLRoute.wireHops(model, checked.map((r) => r.points)) : [];
    const mismatched = model.wires.filter((w, i) => {
      const r = checked[i];
      const base = wireEls[i].querySelector(".w-base");
      // A rounded wire is a path, not a polyline.
      if (w.r !== undefined) return WLRoute.pathData(r.points, w.r, checkedHops[i]) !== base.getAttribute("d");
      return r.points.map((p) => fmt(p[0]) + "," + fmt(p[1])).join(" ") !== base.getAttribute("points");
    });
    if (mismatched.length) console.warn("wireloom: viewer and compiler routes differ for", mismatched.map((w) => w.id));

    // Small scripting hook (automation, tests, future integrations).
    window.wireloom = { layoutJson, routeMismatches: mismatched.map((w) => w.id) };

    markClean(`${model.nodes.length} nodes · ${model.wires.length} wires`);
  })();
}
