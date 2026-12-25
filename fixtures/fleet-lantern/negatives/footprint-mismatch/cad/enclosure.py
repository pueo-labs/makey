"""FreeCAD parametric enclosure script for Fleet Lantern (Custom Carrier Variant)."""
import os
import FreeCAD
import Part

OUTER_W = 62.00
OUTER_D = 36.00
OUTER_H = 26.00
WALL = 2.40

outer = Part.makeBox(OUTER_W, OUTER_D, OUTER_H)
cavity = Part.makeBox(
    OUTER_W - 2 * WALL,
    OUTER_D - 2 * WALL,
    OUTER_H - 2 * WALL,
    FreeCAD.Vector(WALL, WALL, WALL),
)
body = outer.cut(cavity)
# Cutout: USB_C_UART
body = body.cut(Part.makeBox(WALL + 1.0, 12.00, 7.00, FreeCAD.Vector(-0.5, 12.00, 6.50)))
# Button: ACK_BUTTON
body = body.cut(Part.makeCylinder(2.00, WALL + 1.0, FreeCAD.Vector(35.00, 15.00, OUTER_H - WALL - 0.5)))
step_out = os.environ.get("MAKEY_STEP_OUT", "enclosure.step")
Part.export([body], step_out)
