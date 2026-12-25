"""FreeCAD parametric enclosure script for Modular Desk Console (Tier 2 Benchmark)."""
import os
import FreeCAD
import Part

OUTER_W = 88.00
OUTER_D = 54.00
OUTER_H = 32.00
WALL = 2.40

outer = Part.makeBox(OUTER_W, OUTER_D, OUTER_H)
cavity = Part.makeBox(
    OUTER_W - 2 * WALL,
    OUTER_D - 2 * WALL,
    OUTER_H - 2 * WALL,
    FreeCAD.Vector(WALL, WALL, WALL),
)
body = outer.cut(cavity)
# Cutout: USB_C_OTG
body = body.cut(Part.makeBox(WALL + 1.0, 12.00, 7.00, FreeCAD.Vector(-0.5, 21.00, 8.50)))
# Cutout: OLED_WINDOW
body = body.cut(Part.makeBox(26.00, 14.00, WALL + 1.0, FreeCAD.Vector(15.00, 20.00, OUTER_H - WALL - 0.5)))
# Button: EC11_SHAFT
body = body.cut(Part.makeCylinder(3.60, WALL + 1.0, FreeCAD.Vector(64.00, 27.00, OUTER_H - WALL - 0.5)))
step_out = os.environ.get("MAKEY_STEP_OUT", "enclosure.step")
Part.export([body], step_out)
