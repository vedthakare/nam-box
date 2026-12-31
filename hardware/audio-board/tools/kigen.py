"""Small KiCad 10 schematic writer: place parts, draw wires, add labels.

Every symbol used is flattened into the project's own library, so the project
opens on any machine without depending on its installed library versions.
"""
import math, pathlib, re, uuid

NS = uuid.UUID("6b1f7f0e-0000-4000-8000-6e616d626f78")
G = 2.54


class Q(str):
    """A string that is written with quotes."""


def parse(text):
    tok = re.findall(r'"(?:[^"\\]|\\.)*"|[()]|[^\s()"]+', text)
    stack = [[]]
    for t in tok:
        if t == "(":
            stack.append([])
        elif t == ")":
            done = stack.pop()
            stack[-1].append(done)
        elif t[0] == '"':
            stack[-1].append(Q(re.sub(r"\\(.)", lambda m: {"n": "\n"}.get(m[1], m[1]), t[1:-1])))
        else:
            stack[-1].append(t)
    return stack[0][0]


def dump(x, ind=0):
    if isinstance(x, list):
        if all(not isinstance(i, list) for i in x):
            return "\t" * ind + "(" + " ".join(atom(i) for i in x) + ")"
        head = [i for i in x if not isinstance(i, list)]
        out = "\t" * ind + "(" + " ".join(atom(i) for i in head)
        for i in x:
            if isinstance(i, list):
                out += "\n" + dump(i, ind + 1)
        return out + "\n" + "\t" * ind + ")"
    return atom(x)


def atom(i):
    if isinstance(i, Q):
        return '"' + i.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'
    if isinstance(i, float):
        return f"{i:.4f}".rstrip("0").rstrip(".") if i else "0"
    return str(i)


def find(x, key):
    return [i for i in x if isinstance(i, list) and i and i[0] == key]


def num(v):
    return round(float(v), 4) + 0.0


class Library:
    """Project symbol library, filled from KiCad's libraries and custom boxes."""

    def __init__(self, kicad_symbols):
        self.src, self.cache, self.syms = pathlib.Path(kicad_symbols), {}, {}

    def _raw(self, lib):
        if lib not in self.cache:
            self.cache[lib] = {s[1]: s for s in find(parse((self.src / f"{lib}.kicad_sym").read_text()), "symbol")}
        return self.cache[lib]

    def take(self, lib, name, new=None):
        new = new or name
        if new in self.syms:
            return new
        raw = self._raw(lib)
        child = s = raw[name]
        while find(s, "extends"):
            s = raw[find(s, "extends")[0][1]]
        base = s[1]
        s = parse(dump(s))
        if child is not s:
            props = {p[1]: p for p in find(child, "property")}
            for i, e in enumerate(s):
                if isinstance(e, list) and e[0] == "property" and e[1] in props:
                    s[i] = parse(dump(props[e[1]]))
        s[1] = Q(new)
        for u in find(s, "symbol"):
            u[1] = Q(new + u[1][len(base):])
        self.syms[new] = s
        return new

    def box(self, name, left, right, top=(), bottom=(), w=20.32):
        """Rectangular custom symbol. Each pin is (number, name, type) or None for a gap."""
        rows = max(len(left), len(right))
        h = (rows + 1) * G
        y0 = math.floor(rows / 2) * G
        hw = w / 2
        pins = []

        def pin(p, x, y, a):
            pins.append(["pin", p[2], "line", ["at", x, y, a], ["length", G],
                         ["name", Q(p[1]), ["effects", ["font", ["size", 1.27, 1.27]]]],
                         ["number", Q(p[0]), ["effects", ["font", ["size", 1.27, 1.27]]]]])
        for i, p in enumerate(left):
            if p: pin(p, -hw - G, y0 - i * G, 0)
        for i, p in enumerate(right):
            if p: pin(p, hw + G, y0 - i * G, 180)
        ytop, ybot = y0 + G, y0 + G - h
        for i, p in enumerate(top):
            pin(p, (i - (len(top) - 1) // 2) * 2 * G, ytop + G, 270)
        for i, p in enumerate(bottom):
            pin(p, (i - (len(bottom) - 1) // 2) * 2 * G, ybot - G, 90)

        def prop(k, v, y, hide=False):
            return ["property", Q(k), Q(v), ["at", 0, y, 0]] + ([["hide", "yes"]] if hide else []) + \
                   [["effects", ["font", ["size", 1.27, 1.27]]]]
        self.syms[name] = ["symbol", Q(name), ["pin_names", ["offset", 1.016]], ["exclude_from_sim", "no"],
                           ["in_bom", "yes"], ["on_board", "yes"],
                           prop("Reference", "U", ytop + 2 * G), prop("Value", name, ytop + G),
                           prop("Footprint", "", 0, True), prop("Datasheet", "", 0, True), prop("Description", "", 0, True),
                           ["symbol", Q(name + "_0_1"),
                            ["rectangle", ["start", -hw, ytop], ["end", hw, ybot],
                             ["stroke", ["width", 0.254], ["type", "default"]], ["fill", ["type", "background"]]]],
                           ["symbol", Q(name + "_1_1")] + pins]

    def pins(self, name, unit=1):
        out = {}
        for u in find(self.syms[name], "symbol"):
            n = int(u[1].rsplit("_", 2)[1])
            if n in (0, unit):
                for p in find(u, "pin"):
                    a = find(p, "at")[0]
                    out.setdefault(find(p, "number")[0][1], (float(a[1]), float(a[2]), int(float(a[3])), find(p, "name")[0][1]))
        return out

    def write(self, path):
        pathlib.Path(path).write_text(dump(["kicad_symbol_lib", ["version", 20241209], ["generator", Q("nambox")],
                                            ["generator_version", Q("10.0")]] + list(self.syms.values())) + "\n")


class Part:
    def __init__(self, sheet, sym, x, y, rot, unit, mirror):
        self.sheet, self.sym, self.x, self.y, self.rot, self.mirror = sheet, sym, x, y, rot, mirror
        self.pins = sheet.lib.pins(sym, unit)

    def _xf(self, px, py):
        r = math.radians(self.rot)
        x, y = px * math.cos(r) - py * math.sin(r), px * math.sin(r) + py * math.cos(r)
        if self.mirror == "y":
            x = -x
        if self.mirror == "x":
            y = -y
        return x, -y

    def p(self, n):
        a = self.pins[str(n)]
        dx, dy = self._xf(a[0], a[1])
        return num(self.x + dx), num(self.y + dy)

    def out(self, n):
        a = math.radians(self.pins[str(n)][2] + 180)
        dx, dy = self._xf(math.cos(a), math.sin(a))
        return round(dx), round(dy)


class Sheet:
    POWER = ()

    def __init__(self, project, name, title, size="A3"):
        self.pr, self.lib, self.name, self.title, self.size = project, project.lib, name, title, size
        self.items, self.used, self.n, self.wires = [], set(), 0, []
        self.uuid = str(uuid.uuid5(NS, project.name + "/" + name))
        self.path = None

    def uid(self):
        self.n += 1
        return Q(str(uuid.uuid5(NS, f"{self.pr.name}/{self.name}/{self.n}")))

    # -- parts ------------------------------------------------------------
    def add(self, sym, ref, val, x, y, rot=0, unit=1, mirror=None, fp="", mpn="", desc="", dnp=False, bom=True, text=None):
        x, y = num(x * G), num(y * G)
        self.used.add(sym)
        part = Part(self, sym, x, y, rot, unit, mirror)
        power = ref.startswith("#")
        key = ref if power else f"{ref}.{unit}"
        ident = Q(str(uuid.uuid5(NS, f"{self.pr.name}/{key}")))
        two = len(part.pins) == 2 and not power
        horiz = two and part.p(list(part.pins)[0])[1] == part.p(list(part.pins)[1])[1]
        xs = [part.p(n)[0] for n in part.pins]; ys = [part.p(n)[1] for n in part.pins]
        if text:
            (rx, ry, rj), (vx, vy, vj) = [(num(x + t[0]), num(y + t[1]), t[2]) for t in text]
        elif two and horiz:
            rx, ry, rj, vx, vy, vj = x, y - 2.54, None, x, y + 2.54, None
        elif two:
            rx, ry, rj, vx, vy, vj = x + 1.9, y - 1.0, "left", x + 1.9, y + 1.0, "left"
        else:
            rx, ry, rj = min(xs) + 2.54, min(ys) - 1.9, "left"
            vx, vy, vj = rx, ry + 1.9 if len(part.pins) < 6 else ry - 1.9, "left"
            if len(part.pins) >= 6:
                ry, vy = ry - 1.9, ry

        def prop(k, v, px, py, hide=False, just=None):
            e = ["effects", ["font", ["size", 1.27, 1.27]]] + ([["justify", just]] if just else [])
            a = 0 if self_rot % 180 == 0 else 90
            return ["property", Q(k), Q(v), ["at", num(px), num(py), a]] + ([["hide", "yes"]] if hide else []) + [e]
        self_rot = rot
        if power:
            up = rot % 360
            d = {0: (0, -3.4), 90: (-3.4, 0), 180: (0, 3.4), 270: (3.4, 0)}[up]
            if val == "GND":
                d = (-d[0], -d[1])
            vx, vy, vj = x + d[0], y + d[1], {(-1): "right", 1: "left"}.get((d[0] > 0) - (d[0] < 0)) if rot % 180 else None
            if rot % 360 == 90 and vj:      # KiCad flips the text of a symbol turned by 90
                vj = {"left": "right", "right": "left"}[vj]
        inst = ["instances", ["project", Q(self.pr.name), ["path", Q(self.path or "/"), ["reference", Q(ref)], ["unit", unit]]]]
        s = ["symbol", ["lib_id", Q("nambox:" + sym)], ["at", x, y, rot]] + ([["mirror", mirror]] if mirror else []) + \
            [["unit", unit], ["exclude_from_sim", "no"], ["in_bom", "yes" if bom and not power else "no"], ["on_board", "yes"],
             ["dnp", "yes" if dnp else "no"], ["uuid", ident],
             prop("Reference", ref, rx, ry, power, rj), prop("Value", val, vx, vy, False, vj),
             prop("Footprint", ("nambox:" + fp) if fp else "", x, y, True), prop("Datasheet", "", x, y, True),
             prop("Description", desc, x, y, True)]
        if mpn:
            s.append(prop("MPN", mpn, x, y, True))
        s.append(inst)
        self.items.append(s)
        if not power and fp:
            self.pr.footprints.add(fp)
        return part

    # -- connections --------------------------------------------------------
    def wire(self, *pts):
        for a, b in zip(pts, pts[1:]):
            if a != b:
                assert a[0] == b[0] or a[1] == b[1], (self.name, a, b)
                self.wires.append((a, b))

    def ell(self, a, b, first="h"):
        self.wire(a, (b[0], a[1]) if first == "h" else (a[0], b[1]), b)

    def net(self, name, pt, d=(1, 0)):
        """Attach a power symbol or a global label at pt, pointing in direction d."""
        if name in self.pr.rails:
            self.pr.npwr += 1
            up = {(0, -1): 0, (-1, 0): 90, (0, 1): 180, (1, 0): 270}[d]
            if name == "GND":
                up = (up + 180) % 360
            self.add("PWR_" + name, f"#PWR{self.pr.npwr:03d}", name, pt[0] / G, pt[1] / G, up)
            return
        a = {(1, 0): 0, (0, -1): 90, (-1, 0): 180, (0, 1): 270}[d]
        just = "left" if a in (0, 90) else "right"
        self.items.append(["global_label", Q(name), ["shape", "passive"], ["at", pt[0], pt[1], a],
                           ["effects", ["font", ["size", 1.27, 1.27]], ["justify", just]], ["uuid", self.uid()]])

    def pin(self, part, n, net, length=1):
        a, d = part.p(n), part.out(n)
        b = (num(a[0] + d[0] * length * G), num(a[1] + d[1] * length * G))
        self.wire(a, b)
        self.net(net, b, d)
        return b

    def nc(self, part, *ns):
        for n in ns:
            x, y = part.p(n)
            self.items.append(["no_connect", ["at", x, y], ["uuid", self.uid()]])

    def flag(self, net, x, y):
        self.pr.nflag += 1
        f = self.add("PWR_FLAG", f"#FLG{self.pr.nflag:02d}", "PWR_FLAG", x, y)
        b = (f.p(1)[0], num(f.p(1)[1] + G))
        self.wire(f.p(1), b)
        self.net(net, b, (0, 1))

    def text(self, s, x, y, size=1.8, bold=False):
        self.items.append(["text", Q(s), ["exclude_from_sim", "no"], ["at", num(x * G), num(y * G), 0],
                           ["effects", ["font", ["size", size, size]] + ([["bold", "yes"]] if bold else []), ["justify", "left", "top"]],
                           ["uuid", self.uid()]])

    def frame(self, x0, y0, x1, y1, title):
        self.items.append(["rectangle", ["start", num(x0 * G), num(y0 * G)], ["end", num(x1 * G), num(y1 * G)],
                           ["stroke", ["width", 0.2], ["type", "dash"]], ["fill", ["type", "none"]], ["uuid", self.uid()]])
        self.text(title, x0 + .5, y0 + .5, 2.2, True)

    # -- output ---------------------------------------------------------------
    def tree(self):
        pts, segs = {}, sorted(set(self.wires))
        for a, b in segs:
            for p in (a, b):
                pts[p] = pts.get(p, 0) + 1
        for p in list(pts):       # a wire end that lands in the middle of another wire
            for a, b in segs:
                if p not in (a, b) and min(a[0], b[0]) <= p[0] <= max(a[0], b[0]) and min(a[1], b[1]) <= p[1] <= max(a[1], b[1]):
                    pts[p] += 2
        for s in self.items:      # pins count as wire ends
            pass
        out = [["wire", ["pts", ["xy", a[0], a[1]], ["xy", b[0], b[1]]], ["stroke", ["width", 0], ["type", "default"]],
                ["uuid", self.uid()]] for a, b in segs]
        out += [["junction", ["at", p[0], p[1]], ["diameter", 0], ["color", 0, 0, 0, 0], ["uuid", self.uid()]]
                for p, c in pts.items() if c >= 3]
        libs = []
        for n in sorted(self.used):
            s = parse(dump(self.lib.syms[n]))
            s[1] = Q("nambox:" + n)
            libs.append(s)
        t = ["kicad_sch", ["version", 20250114], ["generator", Q("nambox")], ["generator_version", Q("10.0")],
             ["uuid", Q(self.uuid)], ["paper", Q(self.size)],
             ["title_block", ["title", Q(self.title)], ["date", Q(self.pr.date)], ["rev", Q(self.pr.rev)],
              ["company", Q("NAM box")], ["comment", 1, Q("Not built or measured. Needs a human review before any order.")]],
             ["lib_symbols"] + libs]
        return t + self.items + out


class Project:
    def __init__(self, name, lib, rails, rev="A", date="2026-12-31"):
        self.name, self.lib, self.rails, self.rev, self.date = name, lib, rails, rev, date
        self.npwr = self.nflag = 0
        self.footprints, self.sheets = set(), []
        for r in rails:
            lib.take("power", "GND" if r == "GND" else "+5V", "PWR_" + r)
            for p in find(lib.syms["PWR_" + r], "property"):
                if p[1] == "Value":
                    p[2] = Q(r)
        lib.take("power", "PWR_FLAG")

    def sheet(self, name, title, size="A3"):
        s = Sheet(self, name, title, size)
        self.sheets.append(s)
        s.path = "/" + self.sheets[0].uuid
        if len(self.sheets) > 1:
            s.path += "/" + str(uuid.uuid5(NS, self.name + "/sheet/" + name))
        return s

    def link(self, root, boxes):
        """Draw the hierarchical sheet boxes on the root sheet."""
        for i, (s, x, y, w, h) in enumerate(boxes):
            root.items.append(
                ["sheet", ["at", num(x * G), num(y * G)], ["size", num(w * G), num(h * G)], ["exclude_from_sim", "no"],
                 ["in_bom", "yes"], ["on_board", "yes"], ["dnp", "no"], ["stroke", ["width", 0.2], ["type", "solid"]],
                 ["fill", ["color", 0, 0, 0, 0.0]], ["uuid", Q(s.path.rsplit("/", 1)[1])],
                 ["property", Q("Sheetname"), Q(s.title), ["at", num(x * G), num(y * G - 0.7), 0],
                  ["effects", ["font", ["size", 1.8, 1.8]], ["justify", "left", "bottom"]]],
                 ["property", Q("Sheetfile"), Q(s.name + ".kicad_sch"), ["at", num(x * G), num((y + h) * G + 0.6), 0],
                  ["effects", ["font", ["size", 1.27, 1.27]], ["justify", "left", "top"]]],
                 ["instances", ["project", Q(self.name), ["path", Q("/" + root.uuid), ["page", Q(str(i + 2))]]]]])

    def write(self, folder):
        folder = pathlib.Path(folder)
        folder.mkdir(parents=True, exist_ok=True)
        for i, s in enumerate(self.sheets):
            t = s.tree()
            if i == 0:
                t.append(["sheet_instances", ["path", Q("/"), ["page", Q("1")]]])
            (folder / f"{s.name}.kicad_sch").write_text(dump(t) + "\n")
        pro = folder / f"{self.name}.kicad_pro"
        if not pro.exists():
            pro.write_text('{"meta": {"filename": "%s", "version": 3}}\n' % pro.name)
        (folder / "sym-lib-table").write_text('(sym_lib_table (version 7)\n  (lib (name "nambox")(type "KiCad")(uri "${KIPRJMOD}/../lib/nambox.kicad_sym")(options "")(descr ""))\n)\n')
        (folder / "fp-lib-table").write_text('(fp_lib_table (version 7)\n  (lib (name "nambox")(type "KiCad")(uri "${KIPRJMOD}/../lib/nambox.pretty")(options "")(descr ""))\n)\n')
