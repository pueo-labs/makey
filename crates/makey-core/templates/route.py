#!/usr/bin/env python3
"""Exchange a KiCad board with the router, and read the finished board back.

  route.py export board.kicad_pcb board.dsn
  route.py import board.kicad_pcb board.ses   (saves the board)
  route.py facts  board.kicad_pcb             (prints JSON)
"""
import json
import sys

import pcbnew


def facts(board):
    mm = pcbnew.ToMM
    box = board.GetBoardEdgesBoundingBox()
    width = pcbnew.FromMM(0.1)  # the outline is drawn with a 0.1 mm line
    pads, holes = {}, []
    for fp in board.GetFootprints():
        for pad in fp.Pads():
            at = [round(mm(pad.GetPosition().x - box.GetX() - width // 2), 3),
                  round(mm(box.GetBottom() - width // 2 - pad.GetPosition().y), 3)]
            if pad.GetAttribute() == pcbnew.PAD_ATTRIB_NPTH:
                holes.append(at)
            else:
                pads[f"{fp.GetReference()}.{pad.GetNumber()}"] = {"net": pad.GetNetname(), "at": at}
    return {"size": [round(mm(box.GetWidth() - width), 3), round(mm(box.GetHeight() - width), 3)],
            "holes": holes, "pads": pads, "tracks": len(board.GetTracks())}


mode, path = sys.argv[1], sys.argv[2]
board = pcbnew.LoadBoard(path)
if mode == "export":
    # The router keeps only its usual gap to the outline and to screw holes, and
    # never hears about wider ones. Show it a slightly smaller board with bigger
    # holes, without saving that.
    for fp in board.GetFootprints():
        for pad in fp.Pads():
            extra = pad.GetLocalClearance() or 0
            if pad.GetAttribute() == pcbnew.PAD_ATTRIB_NPTH and extra:
                big = pad.GetDrillSizeX() + 2 * extra
                pad.SetDrillSize(pcbnew.VECTOR2I(big, big))
                pad.SetSize(pcbnew.VECTOR2I(big, big))
    inset = pcbnew.FromMM(0.3)
    for line in board.GetDrawings():
        if line.GetLayer() == pcbnew.Edge_Cuts:
            a, b = line.GetStart(), line.GetEnd()
            line.SetStart(pcbnew.VECTOR2I(min(a.x, b.x) + inset, min(a.y, b.y) + inset))
            line.SetEnd(pcbnew.VECTOR2I(max(a.x, b.x) - inset, max(a.y, b.y) - inset))
    if not pcbnew.ExportSpecctraDSN(board, sys.argv[3]):
        sys.exit("could not export the board for routing")
elif mode == "import":
    if not pcbnew.ImportSpecctraSES(board, sys.argv[3]):
        sys.exit("could not import the routed board")
    pcbnew.SaveBoard(path, board)
print("FACTS " + json.dumps(facts(board)))
