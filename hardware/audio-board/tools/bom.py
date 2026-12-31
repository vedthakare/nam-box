"""Parts lists from the two netlists: bom.py <main netlist> <control netlist> <output csv>"""
import csv, pathlib, re, sys
from kigen import find, parse

rows = {}
for board, path in (("audio", sys.argv[1]), ("control", sys.argv[2])):
    for c in find(find(parse(open(path).read()), "components")[0], "comp"):
        ref, val = str(find(c, "ref")[0][1]), str(find(c, "value")[0][1])
        f = {str(find(x, "name")[0][1]): str(x[2]) for x in (find(find(c, "fields")[0], "field") if find(c, "fields") else []) if len(x) > 2}
        if re.match(r"(TP|H|JP)\d", ref): continue          # bare copper, nothing to buy
        k = (f.get("MPN", ""), val if ref[0] in "RCL" else "", str(find(c, "footprint")[0][1]).split(":")[1])
        r = rows.setdefault(k, {"val": val, "desc": f.get("Description", ""), "audio": [], "control": []})
        r[board].append(ref)

stock = {r["part"]: r for r in csv.DictReader(open(pathlib.Path(__file__).with_name("sourcing.csv")))}
num = lambda s: (re.sub(r"\d", "", s), int(re.sub(r"\D", "", s)))
with open(sys.argv[3], "w", newline="") as fh:
    w = csv.writer(fh, lineterminator="\n")
    w.writerow(["Qty for one box", "Part number", "Value", "Description", "Audio board", "Control board", "Footprint", "Unit price", "In stock", "Seller", "Page date", "Note"])
    for (mpn, _, fp), r in sorted(rows.items(), key=lambda x: num((x[1]["audio"] + x[1]["control"])[0])):
        a, c = sorted(r["audio"], key=num), sorted(r["control"], key=num)
        w.writerow([len(a) + len(c), mpn, r["val"], r["desc"], " ".join(a), " ".join(c), fp] + [stock.get(mpn, {}).get(k) or "" for k in ("price", "stock", "seller", "date", "note")])
    # not on either board
    for mpn, desc, q, fp in (("FC681374V", "Cliff 3.5 mm stereo panel jack with tip break contact", 1, "Panel, wired to J6"),
                             ("PHR-8", "JST PH housing, 8-way, with crimped leads", 2, "Cable J7 to control J1, pin 1 to pin 1"),
                             ("PHR-5", "JST PH housing, 5-way, with crimped leads", 1, "Cable J6 to the jack")):
        w.writerow([q, mpn, "", desc, "", "", fp] + [stock.get(mpn, {}).get(k) or "" for k in ("price", "stock", "seller", "date", "note")])
