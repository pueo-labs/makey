#!/usr/bin/env python3
"""Extract mechanical and electrical facts from a manufacturer's EAGLE .brd file.

Dimensions, hole positions, pad nets and connector positions come from the
file. Nothing here is typed from memory. Coordinates are rebased so the board's
lower-left corner is (0, 0), in mm, seen from the component side.
"""
import hashlib
import math
import re
import sys
import xml.etree.ElementTree as ET


def _rot(spec):
    spec = spec or "R0"
    return "M" in spec, float(re.sub(r"[^0-9.]", "", spec) or 0)


def _place(el, x, y):
    mirrored, ang = _rot(el.get("rot"))
    if mirrored:
        x = -x
    a = math.radians(ang)
    return (float(el.get("x")) + x * math.cos(a) - y * math.sin(a),
            float(el.get("y")) + x * math.sin(a) + y * math.cos(a))


def _arc_points(x1, y1, x2, y2, curve, n=16):
    if not curve:
        return [(x1, y1), (x2, y2)]
    th = math.radians(curve)
    dx, dy = x2 - x1, y2 - y1
    k = 0.5 / math.tan(th / 2)
    cx, cy = (x1 + x2) / 2 - dy * k, (y1 + y2) / 2 + dx * k
    a0 = math.atan2(y1 - cy, x1 - cx)
    r = math.hypot(x1 - cx, y1 - cy)
    return [(cx + r * math.cos(a0 + th * i / n), cy + r * math.sin(a0 + th * i / n)) for i in range(n + 1)]


def _strips(quad, count=8):
    """Upright boxes that together cover a turned rectangle.

    One bounding box would claim empty corners, where mounting posts may stand.
    """
    low, high = min(y for _, y in quad), max(y for _, y in quad)
    edges = list(zip(quad, quad[1:] + quad[:1]))
    cuts = [low + (high - low) * i / count for i in range(count + 1)]
    out = []
    for a, b in zip(cuts, cuts[1:]):
        xs = [x for x, y in quad if a <= y <= b]
        for (x1, y1), (x2, y2) in edges:
            for y in (a, b):
                if y1 != y2 and min(y1, y2) <= y <= max(y1, y2):
                    xs.append(x1 + (x2 - x1) * (y - y1) / (y2 - y1))
        out.append((min(xs), a, max(xs), b))
    return out


def parse(path):
    raw = open(path, "rb").read()
    board = ET.fromstring(raw).find("./drawing/board")
    pkgs = {}
    for lib in board.findall("./libraries/library"):
        for p in lib.findall("./packages/package"):
            pkgs[(lib.get("name"), lib.get("urn"), p.get("name"))] = p
    nets = {}
    for s in board.findall("./signals/signal"):
        for c in s.findall("contactref"):
            nets[(c.get("element"), c.get("pad"))] = s.get("name")
    outline, holes = [], []
    f = lambda e, k: float(e.get(k) or 0)
    for w in board.findall("./plain/wire"):
        if w.get("layer") == "20":
            outline += _arc_points(f(w, "x1"), f(w, "y1"), f(w, "x2"), f(w, "y2"), f(w, "curve"))
    for h in board.findall("./plain/hole"):
        holes.append((f(h, "x"), f(h, "y"), f(h, "drill")))
    pads, comps = [], []
    for el in board.findall("./elements/element"):
        p = pkgs.get((el.get("library"), el.get("library_urn"), el.get("package")))
        if p is None:
            continue
        for w in p.findall("wire"):
            if w.get("layer") == "20":
                for x, y in _arc_points(f(w, "x1"), f(w, "y1"), f(w, "x2"), f(w, "y2"), f(w, "curve")):
                    outline.append(_place(el, x, y))
        for h in p.findall("hole"):
            holes.append((*_place(el, f(h, "x"), f(h, "y")), f(h, "drill")))
        for pad in p.findall("pad"):
            pads.append({"el": el.get("name"), "pad": pad.get("name"), "pkg": p.get("name"),
                         "net": nets.get((el.get("name"), pad.get("name"))),
                         "xy": _place(el, f(pad, "x"), f(pad, "y")), "drill": f(pad, "drill")})
        ext, local = [], []
        for w in p.findall("wire"):
            if w.get("layer") in ("21", "51"):
                local += [(f(w, "x1"), f(w, "y1")), (f(w, "x2"), f(w, "y2"))]
                ext += [_place(el, f(w, "x1"), f(w, "y1")), _place(el, f(w, "x2"), f(w, "y2"))]
        for s in p.findall("smd"):
            hw, hh = f(s, "dx") / 2, f(s, "dy") / 2
            if _rot(s.get("rot"))[1] % 180 == 90:
                hw, hh = hh, hw
            for sx in (-1, 1):
                for sy in (-1, 1):
                    local.append((f(s, "x") + sx * hw, f(s, "y") + sy * hh))
                    ext.append(_place(el, *local[-1]))
        mirrored, ang = _rot(el.get("rot"))
        strips = None
        if local and ang % 90:
            for pad in p.findall("pad"):
                x, y, half = f(pad, "x"), f(pad, "y"), (f(pad, "diameter") or f(pad, "drill") + 0.8) / 2
                local += [(x - half, y - half), (x + half, y + half)]
            (ax, bx), (ay, by) = ((min(v), max(v)) for v in zip(*local))
            strips = _strips([_place(el, *c) for c in ((ax, ay), (bx, ay), (bx, by), (ax, by))])
        comps.append({"name": el.get("name"), "value": el.get("value") or "", "pkg": p.get("name"),
                      "at": (f(el, "x"), f(el, "y")), "angle": ang, "bottom": mirrored, "strips": strips,
                      "bbox": (min(a for a, _ in ext), min(b for _, b in ext), max(a for a, _ in ext), max(b for _, b in ext)) if ext else None})
    x0, y0 = min(p[0] for p in outline), min(p[1] for p in outline)
    w, h = max(p[0] for p in outline) - x0, max(p[1] for p in outline) - y0
    r = lambda v: round(v + 0.0, 3)
    for c in comps:
        c["at"] = (r(c["at"][0] - x0), r(c["at"][1] - y0))
        if c["bbox"]:
            b = c["bbox"]
            c["bbox"] = (r(b[0] - x0), r(b[1] - y0), r(b[2] - x0), r(b[3] - y0))
        if c["strips"]:
            c["strips"] = [(r(b[0] - x0), r(b[1] - y0), r(b[2] - x0), r(b[3] - y0)) for b in c["strips"]]
    for p in pads:
        p["xy"] = (r(p["xy"][0] - x0), r(p["xy"][1] - y0))
    return {"sha256": hashlib.sha256(raw).hexdigest(), "size_mm": (r(w), r(h)),
            "holes": sorted((r(x - x0), r(y - y0), r(d)) for x, y, d in holes),
            "pads": pads, "components": comps}


if __name__ == "__main__":
    for path in sys.argv[1:]:
        b = parse(path)
        print("==", path, b["size_mm"])
        print("  mount holes", [h for h in b["holes"] if h[2] >= 2])
        for c in b["components"]:
            if re.search(r"USB|JST|OLED|TFT|LCD|ENCODER|KAILH|MX|POT|SLIDE|BUTTON|KMR|SW", c["pkg"] + c["value"], re.I):
                print("  ", c["name"], c["pkg"], c["value"], "at", c["at"], "ang", c["angle"], "bottom" if c["bottom"] else "", "bbox", c["bbox"])
        groups = {}
        for p in b["pads"]:
            if p["drill"] >= 0.8:
                groups.setdefault((p["el"], p["pkg"]), []).append((p["pad"], p["net"], p["xy"]))
        for k, v in groups.items():
            print("  hdr", k, v)
