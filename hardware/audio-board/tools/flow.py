"""Two stages: 'place' writes the board and a DSN file for Freerouting, 'finish' reads the routes back."""
import pathlib, re
import pcbnew
from layout import Layout
import silk


def run(name, argv, origin, table, outline, tune, finish):
    stage, net, work = argv[1:4]
    if stage == "place":
        L = Layout(name, net, *origin, "2026-12-31")
        L.place(table); L.check(); L.outline(outline); tune(L)
        L.save()
        dsn = pathlib.Path(work) / f"{name}.dsn"
        assert pcbnew.ExportSpecctraDSN(L.b, str(dsn))
        # Planes are finished: their pads have vias. The router only sees the pins listed in todo.
        s = dsn.read_text()
        for net, pins in L.todo.items():
            s = re.sub(r"\(net \"?" + re.escape(net) + r"\"?\s*\(pins[^)]*\)", lambda m: f"(net {net} (pins {' '.join(pins)})", s)
        dsn.write_text(s)
    else:
        L = Layout(name, net, *origin, "2026-12-31", load=True)
        assert pcbnew.ImportSpecctraSES(L.b, f"{work}/{name}.ses")
        L.prune(); finish(L)
        silk.place(L)
        pcbnew.ZONE_FILLER(L.b).Fill(L.b.Zones())
        L.save()
