// Parametric enclosure for Modular Desk Console (Tier 2 Benchmark)
// Generated from makey.project.json; preserve user edits via diff/apply.
outer_w = 88.00;
outer_d = 54.00;
outer_h = 32.00;
wall = 2.40;

difference() {
  cube([outer_w, outer_d, outer_h]);
  translate([wall, wall, wall])
    cube([outer_w - 2*wall, outer_d - 2*wall, outer_h - 2*wall]);
  // Cutout: USB_C_OTG (front_x_min)
  translate([-0.5, 21.00, 8.50]) cube([wall + 1.0, 12.00, 7.00]);
  // Cutout: OLED_WINDOW (top_z_max)
  translate([15.00, 20.00, outer_h - wall - 0.5]) cube([26.00, 14.00, wall + 1.0]);
  // Button: EC11_SHAFT
  translate([64.00, 27.00, outer_h - wall - 0.5]) cylinder(d=7.20, h=wall + 1.0, $fn=32);
}
