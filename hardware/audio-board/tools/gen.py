"""Regenerate both schematics and the project libraries: gen.py <kicad symbols folder> <kicad footprints folder>"""
import pathlib, shutil, sys
import main_board

HERE = pathlib.Path(__file__).resolve().parent.parent


def footprints(names, src, dst):
    dst.mkdir(parents=True, exist_ok=True)
    for n in sorted(names):
        if (dst / f"{n}.kicad_mod").exists():
            continue
        hit = list(pathlib.Path(src).glob(f"*.pretty/{n}.kicad_mod"))
        assert hit, n
        shutil.copy(hit[0], dst)


if __name__ == "__main__":
    sy, fp = sys.argv[1:3]
    pr = main_board.build(sy, HERE / "main")
    pr.lib.write(HERE / "lib" / "nambox.kicad_sym")
    names = set(pr.footprints)
    try:
        import control_board
        p2 = control_board.build(sy, HERE / "control")
        names |= p2.footprints
        pr.lib.syms.update(p2.lib.syms); pr.lib.write(HERE / "lib" / "nambox.kicad_sym")
    except ImportError:
        pass
    footprints(names, fp, HERE / "lib" / "nambox.pretty")
