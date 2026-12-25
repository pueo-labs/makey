"""FreeCAD parametric enclosure script for Modular Desk Console (Tier 2 Benchmark)."""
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
Part.export([body], "enclosure.step")
