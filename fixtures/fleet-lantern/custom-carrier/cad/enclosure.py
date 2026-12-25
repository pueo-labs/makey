"""FreeCAD parametric enclosure script for Fleet Lantern (Custom Carrier Variant)."""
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
Part.export([body], "enclosure.step")
