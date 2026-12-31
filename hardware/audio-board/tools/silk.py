"""Find a readable spot for every reference on the silkscreen."""
import pcbnew
from pcbnew import FromMM, ToMM, VECTOR2I, EDA_ANGLE


def box(b, g=0.0):
    return ToMM(b.GetLeft()) - g, ToMM(b.GetTop()) - g, ToMM(b.GetRight()) + g, ToMM(b.GetBottom()) + g


def hit(a, b):
    return a[0] < b[2] and b[0] < a[2] and a[1] < b[3] and b[1] < a[3]


def place(L):
    b = L.b
    edge = box(b.GetBoardEdgesBoundingBox(), -.4)
    outline = pcbnew.SHAPE_POLY_SET(); b.GetBoardPolygonOutlines(outline, False)
    hard, bodies = {0: [], 1: []}, {0: [], 1: []}
    for f in b.GetFootprints():
        for p in f.Pads():
            for s in ((0, 1) if p.GetAttribute() in (pcbnew.PAD_ATTRIB_PTH, pcbnew.PAD_ATTRIB_NPTH) else (int(f.IsFlipped()),)):
                hard[s].append(box(p.GetBoundingBox(), .12))
        for g in f.GraphicalItems():
            if g.GetLayer() in (pcbnew.F_SilkS, pcbnew.B_SilkS) and isinstance(g, pcbnew.PCB_SHAPE):
                hard[int(g.GetLayer() == pcbnew.B_SilkS)].append(box(g.GetBoundingBox(), .05) if g.GetShape() == pcbnew.SHAPE_T_SEGMENT else (0, 0, 0, 0))
        bodies[int(f.IsFlipped())].append((f.GetReference(), box(f.GetBoundingBox(False), 0)))
    for d in b.GetDrawings():
        if d.GetLayer() in (pcbnew.F_SilkS, pcbnew.B_SilkS):
            hard[int(d.GetLayer() == pcbnew.B_SilkS)].append(box(d.GetBoundingBox(), .1))
    left = []
    for f in sorted(b.GetFootprints(), key=lambda f: f.GetArea()):
        ref, s = f.GetReference(), int(f.IsFlipped())
        t = f.Reference()
        if ref.startswith("SH"):
            t.SetVisible(False); continue
        x0, y0, x1, y1 = box(f.GetBoundingBox(False), 0)
        cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
        best = None
        big = ref[0] in "UAJKH" or ref.startswith(("SW", "TP"))
        for size in ((1.0, .8, .7) if big else (.8, .7)):
            w, h = size * .95 * len(ref), size * 1.25
            for ang in (0, 90):
                tw, th = (w, h) if ang == 0 else (h, w)
                spots = [(cx, cy)] if big and ref[0] != "U" else []
                for k in (.1, .4, .8):
                    spots += [(cx, y0 - th / 2 - k), (cx, y1 + th / 2 + k), (x0 - tw / 2 - k, cy), (x1 + tw / 2 + k, cy)]
                    for q in (-.8, .8):
                        spots += [(cx + q, y0 - th / 2 - k), (cx + q, y1 + th / 2 + k), (x0 - tw / 2 - k, cy + q), (x1 + tw / 2 + k, cy + q)]
                for i, (x, y) in enumerate(spots):
                    r = (x - tw / 2, y - th / 2, x + tw / 2, y + th / 2)
                    if any(hit(r, q) for q in hard[s]) or not all(outline.Contains(VECTOR2I(FromMM(u), FromMM(v))) for u in (r[0], r[2]) for v in (r[1], r[3])):
                        continue
                    cost = i * .05 + (1 - size) * 6 + (ang == 90) * .3 + sum(8 for n, q in bodies[s] if n != ref and hit(r, q))
                    if best is None or cost < best[0]:
                        best = (cost, x, y, size, ang, r)
        if best is None:
            left.append(ref); t.SetVisible(False); continue
        _, x, y, size, ang, r = best
        t.SetTextSize(VECTOR2I(FromMM(size), FromMM(size))); t.SetTextThickness(FromMM(size * .15))
        t.SetPosition(VECTOR2I(FromMM(x), FromMM(y))); t.SetKeepUpright(True); t.SetTextAngle(EDA_ANGLE(ang, pcbnew.DEGREES_T))
        t.SetVisible(True); hard[s].append(r)
    print("references without room on the silkscreen:", left or "none")
