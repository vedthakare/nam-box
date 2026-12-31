#!/bin/bash
# Rebuild everything in this folder from the scripts in tools/. Needs only Docker.
#   ./build.sh          schematics, boards, checks and fabrication files
#   ./build.sh check    electrical and design rule checks only
# The routes in tools/routes/ belong to the placement in tools/*_layout.py: after moving a part, route again
# (README.md, "Changing the design").
set -euo pipefail
cd "$(dirname "$0")"
if [ -z "${IN_KICAD:-}" ]; then
  exec docker run --rm -u 0 -e HOME=/tmp -e IN_KICAD=1 -v "$PWD:/w" -w /w "${KICAD_IMAGE:-kicad/kicad:10.0.9-full}" ./build.sh "$@"
fi
W=$(mktemp -d); q() { "$@" 2>&1 | grep -v -e Debug -e destructor || true; }
if [ "${1:-}" != check ]; then
  python3 tools/gen.py /usr/share/kicad/symbols /usr/share/kicad/footprints
  for b in main:audio-board control:control-board; do
    d=${b%:*}; n=${b#*:}
    kicad-cli sch export netlist -o "$W/$d.net" "$d/$n.kicad_sch" >/dev/null
    q python3 "tools/${d}_layout.py" place "$W/$d.net" "$W" >/dev/null
    cp "tools/routes/$n.ses" "$W/"
    q python3 "tools/${d}_layout.py" finish "$W/$d.net" "$W"
  done
  python3 tools/bom.py "$W/main.net" "$W/control.net" bom.csv
fi
for b in main:audio-board control:control-board; do
  d=${b%:*}; n=${b#*:}
  kicad-cli sch erc --severity-all --exit-code-violations -o "$W/erc.rpt" "$d/$n.kicad_sch" || { cat "$W/erc.rpt"; exit 1; }
  kicad-cli pcb drc --severity-error --schematic-parity --exit-code-violations -o "$W/drc.rpt" "$d/$n.kicad_pcb" || { cat "$W/drc.rpt"; exit 1; }
  [ "${1:-}" = check ] && continue
  o=fab/$n; rm -rf "$o"; mkdir -p "$o/gerbers"
  kicad-cli pcb export gerbers --subtract-soldermask -l F.Cu,In1.Cu,In2.Cu,B.Cu,F.Mask,B.Mask,F.SilkS,B.SilkS,F.Paste,B.Paste,Edge.Cuts -o "$o/gerbers/" "$d/$n.kicad_pcb" >/dev/null
  kicad-cli pcb export drill --excellon-separate-th -o "$o/gerbers/" "$d/$n.kicad_pcb" >/dev/null
  kicad-cli pcb export pos --format csv --units mm -o "$o/$n-positions.csv" "$d/$n.kicad_pcb" >/dev/null
  (cd "$o/gerbers" && python3 -m zipfile -c "../$n-gerbers.zip" ./*); rm -r "$o/gerbers"
  kicad-cli sch export pdf -o "$o/$n-schematic.pdf" "$d/$n.kicad_sch" >/dev/null
  kicad-cli pcb export pdf --mode-single -l F.Fab,F.Mask,Edge.Cuts -o "$o/$n-assembly.pdf" "$d/$n.kicad_pcb" >/dev/null
  kicad-cli pcb render --side top --quality high -w 1600 -h 1600 -o "$o/$n-top.png" "$d/$n.kicad_pcb" >/dev/null
  kicad-cli pcb render --side bottom -w 1600 -h 1600 -o "$o/$n-bottom.png" "$d/$n.kicad_pcb" >/dev/null
done
rm -f main/*.lck control/*.lck main/*.kicad_prl control/*.kicad_prl
echo "All checks passed."
