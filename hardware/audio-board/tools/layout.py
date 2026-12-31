"""Build a board file from the netlist and a placement table. Runs inside KiCad's Python.

Positions use the enclosure's axes (docs in ../README.md): X right, Y toward the rear, in mm.
"""
import math, pathlib, sys
import pcbnew
from pcbnew import VECTOR2I, EDA_ANGLE, FromMM

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from kigen import find, parse

HERE = pathlib.Path(__file__).resolve().parent.parent
CU = {"F": pcbnew.F_Cu, "1": pcbnew.In1_Cu, "2": pcbnew.In2_Cu, "B": pcbnew.B_Cu}


class Layout:
    def __init__(self, name, netfile, ox, oy, date, load=False):
        self.ox, self.oy, self.todo = ox, oy, {"GND": []}
        self.path = str(HERE / name.split("-")[0].replace("audio", "main") / f"{name}.kicad_pcb")
        self.b = None if load else pcbnew.NewBoard(self.path)
        if load:
            self.b = pcbnew.LoadBoard(self.path)
            self.nets = {str(k): v for k, v in self.b.GetNetsByName().items()}
            return
        b = self.b
        b.SetCopperLayerCount(4)
        b.SetLayerName(pcbnew.In1_Cu, "In1.Cu"); b.SetLayerType(pcbnew.In1_Cu, pcbnew.LT_POWER); b.SetLayerType(pcbnew.In2_Cu, pcbnew.LT_POWER)
        ds = b.GetDesignSettings()
        ds.SetBoardThickness(FromMM(1.6))
        ds.m_TrackMinWidth, ds.m_MinClearance = FromMM(.15), FromMM(.15)
        ds.m_ViasMinSize, ds.m_MinThroughDrill, ds.m_ViasMinAnnularWidth = FromMM(.5), FromMM(.3), FromMM(.1)
        ds.m_CopperEdgeClearance, ds.m_HoleClearance, ds.m_HoleToHoleMin = FromMM(.3), FromMM(.25), FromMM(.25)
        ds.m_MinSilkTextHeight = FromMM(.7)
        ns = ds.m_NetSettings
        d = ns.GetDefaultNetclass()
        d.SetClearance(FromMM(.15)); d.SetTrackWidth(FromMM(.2)); d.SetViaDiameter(FromMM(.6)); d.SetViaDrill(FromMM(.3))
        p = pcbnew.NETCLASS("Power")
        p.SetClearance(FromMM(.15)); p.SetTrackWidth(FromMM(.4)); p.SetViaDiameter(FromMM(.7)); p.SetViaDrill(FromMM(.3))
        ns.SetNetclass("Power", p)
        b.GetTitleBlock().SetTitle(name); b.GetTitleBlock().SetRevision("A"); b.GetTitleBlock().SetDate(date)
        self.nl = parse(pathlib.Path(netfile).read_text())
        self.pinnet, self.nets = {}, {}
        for n in find(find(self.nl, "nets")[0], "net"):
            nm = str(find(n, "name")[0][1])
            ni = pcbnew.NETINFO_ITEM(b, nm); b.Add(ni); self.nets[nm] = ni
            if nm[0] == "+" or nm in ("OUT_SLEEVE", "PH_L", "PH_R", "AMPO_L", "AMPO_R", "AMP_VSS"):
                ns.SetNetclassPatternAssignment(nm, "Power")
            for q in find(n, "node"):
                self.pinnet[(find(q, "ref")[0][1], find(q, "pin")[0][1])] = ni
        self.comps = {find(c, "ref")[0][1]: c for c in find(find(self.nl, "components")[0], "comp")}
        self.done = set()

    def at(self, x, y):
        return VECTOR2I(FromMM(x + self.ox), FromMM(self.oy - y))

    def place(self, table):
        lib = str(HERE / "lib" / "nambox.pretty")
        for ref, (x, y, rot, *side) in table.items():
            c = self.comps[ref]
            fpid = str(find(c, "footprint")[0][1]).split(":")[1]
            f = pcbnew.FootprintLoad(lib, fpid)
            f.SetFPID(pcbnew.LIB_ID("nambox", fpid))
            f.SetReference(ref); f.SetValue(str(find(c, "value")[0][1]))
            sp = find(c, "sheetpath")[0]
            f.SetPath(pcbnew.KIID_PATH(find(sp, "tstamps")[0][1] + find(c, "tstamps")[0][1]))
            f.SetSheetname(str(find(sp, "names")[0][1]))
            for p in find(c, "property"):
                if len(p) > 1 and find(p, "name") and find(p, "value") and str(find(p, "name")[0][1]) in ("exclude_from_bom",):
                    f.SetExcludedFromBOM(True)
            for fl in find(find(c, "fields")[0], "field") if find(c, "fields") else []:
                nm = str(find(fl, "name")[0][1])
                if nm in ("MPN", "Description") and len(fl) > 2:
                    f.SetField(nm, str(fl[2]))
                    for g in f.GetFields():
                        if g.GetName() == nm: g.SetVisible(False)
            f.SetPosition(self.at(x, y)); f.SetOrientation(EDA_ANGLE(rot, pcbnew.DEGREES_T))
            for p in f.Pads():
                n = self.pinnet.get((ref, p.GetNumber()))
                if n: p.SetNet(n)
            r = f.Reference(); r.SetTextSize(VECTOR2I(FromMM(.8), FromMM(.8))); r.SetTextThickness(FromMM(.12))
            f.Value().SetVisible(False)
            self.b.Add(f); self.done.add(ref)
            if side: f.Flip(self.at(x, y), pcbnew.FLIP_DIRECTION_LEFT_RIGHT)
        return self

    def check(self):
        assert not set(self.comps) - self.done, sorted(set(self.comps) - self.done)

    def outline(self, pts, r=2.0):
        """Closed outline with rounded corners."""
        n = len(pts); ends = []
        for i, p in enumerate(pts):
            a, c = pts[i - 1], pts[(i + 1) % n]
            u = [(a[k] - p[k]) / math.dist(a, p) for k in (0, 1)]; v = [(c[k] - p[k]) / math.dist(c, p) for k in (0, 1)]
            s, e = [p[k] + u[k] * r for k in (0, 1)], [p[k] + v[k] * r for k in (0, 1)]
            ce = [p[k] + (u[k] + v[k]) * r for k in (0, 1)]
            m = [ce[k] - (u[k] + v[k]) * r / math.sqrt(2) for k in (0, 1)]
            ends.append((s, m, e))
        for i in range(n):
            s, m, e = ends[i]
            g = pcbnew.PCB_SHAPE(self.b, pcbnew.SHAPE_T_ARC); g.SetArcGeometry(self.at(*s), self.at(*m), self.at(*e)); self._edge(g)
            g = pcbnew.PCB_SHAPE(self.b, pcbnew.SHAPE_T_SEGMENT); g.SetStart(self.at(*e)); g.SetEnd(self.at(*ends[(i + 1) % n][0])); self._edge(g)

    def _edge(self, g):
        g.SetLayer(pcbnew.Edge_Cuts); g.SetWidth(FromMM(.1)); self.b.Add(g)

    def zone(self, net, layer, pts, prio=0, name="", clearance=.2, solid=False):
        z = pcbnew.ZONE(self.b); z.SetLayer(CU[layer]); z.SetNet(self.nets[net]); z.SetZoneName(name or f"{net}_{layer}")
        o = z.Outline(); o.NewOutline()
        for p in pts: o.Append(self.at(*p))
        z.SetAssignedPriority(prio); z.SetLocalClearance(FromMM(clearance)); z.SetMinThickness(FromMM(.2))
        z.SetThermalReliefGap(FromMM(.25)); z.SetThermalReliefSpokeWidth(FromMM(.35))
        z.SetPadConnection(pcbnew.ZONE_CONNECTION_FULL if solid else pcbnew.ZONE_CONNECTION_THERMAL)
        z.SetIslandRemovalMode(pcbnew.ISLAND_REMOVAL_MODE_ALWAYS)
        self.b.Add(z); return z

    def keepout(self, layers, pts, name, tracks=True, vias=False, copper=False):
        z = pcbnew.ZONE(self.b); z.SetIsRuleArea(True); z.SetZoneName(name)
        ls = pcbnew.LSET()
        for l in layers: ls.AddLayer(CU[l])
        z.SetLayerSet(ls)
        z.SetDoNotAllowTracks(tracks); z.SetDoNotAllowVias(vias); z.SetDoNotAllowPads(False)
        z.SetDoNotAllowFootprints(False); z.SetDoNotAllowZoneFills(copper)
        o = z.Outline(); o.NewOutline()
        for p in pts: o.Append(self.at(*p))
        self.b.Add(z)

    def track(self, net, layer, *pts, w=.25):
        for a, c in zip(pts, pts[1:]):
            t = pcbnew.PCB_TRACK(self.b); t.SetStart(self.at(*a)); t.SetEnd(self.at(*c)); t.SetLayer(CU[layer])
            t.SetWidth(FromMM(w)); t.SetNet(self.nets[net]); t.SetLocked(True); self.b.Add(t)

    def via(self, net, x, y, d=.6, h=.3, lock=True):
        v = pcbnew.PCB_VIA(self.b); v.SetPosition(self.at(x, y)); v.SetWidth(FromMM(d)); v.SetDrill(FromMM(h))
        v.SetLayerPair(pcbnew.F_Cu, pcbnew.B_Cu); v.SetNet(self.nets[net]); v.SetLocked(lock); self.b.Add(v)

    def text(self, s, x, y, size=1.0, layer=pcbnew.F_SilkS, rot=0, just=0):
        t = pcbnew.PCB_TEXT(self.b); t.SetText(s); t.SetPosition(self.at(x, y)); t.SetLayer(pcbnew.F_SilkS if layer == "B" else layer)
        t.SetTextSize(VECTOR2I(FromMM(size), FromMM(size))); t.SetTextThickness(FromMM(size * .15))
        t.SetTextAngle(EDA_ANGLE(rot, pcbnew.DEGREES_T))
        if layer in (pcbnew.B_SilkS, "B"): t.SetLayer(pcbnew.B_SilkS); t.SetMirrored(True)
        self.b.Add(t)

    def pad(self, ref, n):
        """Centre of a pad in enclosure coordinates."""
        q = self.b.FindFootprintByReference(ref).FindPadByNumber(str(n)).GetPosition()
        return round(pcbnew.ToMM(q.x) - self.ox, 3), round(self.oy - pcbnew.ToMM(q.y), 3)

    def power(self, net, pts, prio=2):
        """A supply area on inner layer 2. Pads above it get vias; returns the pins the router must still reach."""
        self.zone(net, "2", pts, prio=prio, name=net + "_2")
        area = pcbnew.SHAPE_POLY_SET(); area.NewOutline()
        for q in pts: area.Append(self.at(*q))
        self.fanout(net, area)
        pins = [(p, f.GetReference() + "-" + p.GetNumber()) for f in self.b.GetFootprints() for p in f.Pads() if p.GetNetname() == net]
        inside = [n for p, n in pins if area.Contains(p.GetPosition())]; outside = [n for p, n in pins if not area.Contains(p.GetPosition())]
        self.todo[net] = outside + inside[:1] if outside else []
        print(net, "area reaches", len(inside), "pads, tracks for", outside or "none")

    def fanout(self, net="GND", area=None):
        """Give every surface pad on this net its own short track and via to the plane."""
        import silk
        T = pcbnew.ToMM
        pads = [(p, f) for f in self.b.GetFootprints() for p in f.Pads()]
        holes = [(T(p.GetPosition().x), T(p.GetPosition().y), T(p.GetDrillSize().x) / 2) for p, f in pads if p.GetDrillSize().x]
        vias = [(T(v.GetPosition().x), T(v.GetPosition().y)) for v in self.b.GetTracks() if v.Type() == pcbnew.PCB_VIA_T]
        other = [(silk.box(p.GetBoundingBox()), p.IsOnLayer(pcbnew.F_Cu), p.IsOnLayer(pcbnew.B_Cu)) for p, f in pads if p.GetNetname() != net]
        segs = [(T(t.GetStart().x), T(t.GetStart().y), T(t.GetEnd().x), T(t.GetEnd().y), T(t.GetWidth()) / 2, t.GetLayer()) for t in self.b.GetTracks()
                if t.Type() == pcbnew.PCB_TRACE_T and t.GetNetname() != net]
        poly = pcbnew.SHAPE_POLY_SET(); self.b.GetBoardPolygonOutlines(poly, False)

        def rect(x, y, q):
            return math.hypot(max(q[0] - x, 0, x - q[2]), max(q[1] - y, 0, y - q[3]))

        def seg(x, y, s):
            dx, dy = s[2] - s[0], s[3] - s[1]
            u = max(0, min(1, ((x - s[0]) * dx + (y - s[1]) * dy) / ((dx * dx + dy * dy) or 1)))
            return math.hypot(x - s[0] - u * dx, y - s[1] - u * dy) - s[4]
        missed = []
        for p, f in pads:
            if p.GetNetname() != net or p.GetAttribute() != pcbnew.PAD_ATTRIB_SMD: continue
            if area is not None and not area.Contains(p.GetPosition()): continue
            x, y = T(p.GetPosition().x), T(p.GetPosition().y); b = silk.box(p.GetBoundingBox()); lay = pcbnew.F_Cu if p.IsOnLayer(pcbnew.F_Cu) else pcbnew.B_Cu
            w = min(.3, b[2] - b[0], b[3] - b[1])
            best = None
            for a in range(0, 360, 15):
                for r in [i * .1 for i in range(3, 36)]:
                    vx, vy = x + r * math.cos(math.radians(a)), y + r * math.sin(math.radians(a))
                    if rect(vx, vy, b) < .32: continue              # keep vias out of solder pads
                    cost = r + (0 if a % 90 == 0 else .15)
                    if best and cost >= best[0]: break
                    if area is not None and not area.Contains(VECTOR2I(FromMM(vx), FromMM(vy))): continue
                    if any(rect(vx, vy, q) < .3 + .17 for q, fr, bk in other) or any(seg(vx, vy, s) < .3 + .17 for s in segs): continue
                    if any(math.hypot(vx - h[0], vy - h[1]) < h[2] + .15 + .27 for h in holes) or any(math.hypot(vx - v[0], vy - v[1]) < .78 for v in vias): continue
                    if not all(poly.Contains(VECTOR2I(FromMM(vx + .8 * math.cos(k)), FromMM(vy + .8 * math.sin(k)))) for k in (0, 1.57, 3.14, 4.71)): continue
                    n = max(2, int(r / .1))
                    if any(any(rect(x + (vx - x) * i / n, y + (vy - y) * i / n, q) < w / 2 + .16 for q, fr, bk in other if (fr if lay == pcbnew.F_Cu else bk)) or
                           any(seg(x + (vx - x) * i / n, y + (vy - y) * i / n, s) < w / 2 + .16 for s in segs if s[5] == lay) for i in range(n + 1)): continue
                    best = (cost, vx, vy); break
            if not best:
                missed.append(f"{f.GetReference()}.{p.GetNumber()}"); continue
            _, vx, vy = best
            e = (vx - self.ox, self.oy - vy)
            self.track(net, "F" if lay == pcbnew.F_Cu else "B", (x - self.ox, self.oy - y), e, w=w); self.via(net, *e); vias.append((vx, vy))
        print(net, "pads without a via of their own:", missed or "none")

    def prune(self):
        """Remove the loose ends a router leaves: tracks and vias that lead nowhere. Planes' own vias stay."""
        planes = {z.GetNetname() for z in self.b.Zones() if not z.GetIsRuleArea()}; gone = 0; seen = set()
        for t in self.b.GetTracks():
            k = (t.GetNetname(), t.GetLayer(), tuple(sorted((q.x, q.y) for q in (t.GetStart(), t.GetEnd()))))
            if t.Type() == pcbnew.PCB_TRACE_T and not t.IsLocked() and k in seen: self.b.Delete(t); gone += 1
            else: seen.add(k)
        while True:
            items = [t for t in self.b.GetTracks() if t.GetNetname() not in planes]; loose = None
            pads = [p for p in self.b.GetPads() if p.GetNetname() not in planes]
            for t in items:
                mates = [m for m in items if m.m_Uuid.AsString() != t.m_Uuid.AsString() and m.GetNetname() == t.GetNetname()]
                mine = [p for p in pads if p.GetNetname() == t.GetNetname()]
                if t.Type() == pcbnew.PCB_VIA_T:
                    ls = {m.GetLayer() for m in mates if m.Type() != pcbnew.PCB_VIA_T and m.HitTest(t.GetPosition())} | {l for p in mine for l in (pcbnew.F_Cu, pcbnew.B_Cu) if p.IsOnLayer(l) and p.HitTest(t.GetPosition())}
                    if len(ls) < 2: loose = t
                elif not t.IsLocked():
                    for q in (t.GetStart(), t.GetEnd()):
                        if not any(m.HitTest(q) if m.Type() == pcbnew.PCB_VIA_T else m.GetLayer() == t.GetLayer() and pcbnew.SEG(m.GetStart(), m.GetEnd()).Distance(q) < FromMM(.005) for m in mates) and not any(p.IsOnLayer(t.GetLayer()) and p.HitTest(q) for p in mine): loose = t
                if loose: break
            if not loose: break
            self.b.Delete(loose); gone += 1
        print("loose ends removed:", gone)

    def save(self):
        pcbnew.SaveBoard(self.path, self.b); return self.path
