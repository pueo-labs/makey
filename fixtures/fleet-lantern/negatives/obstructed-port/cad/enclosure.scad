// Parametric enclosure for Fleet Lantern (Custom Carrier Variant)
// Generated from makey.project.json; preserve user edits via diff/apply.
outer_w = 62.00;
outer_d = 36.00;
outer_h = 26.00;
wall = 2.40;

difference() {
  cube([outer_w, outer_d, outer_h]);
  translate([wall, wall, wall])
    cube([outer_w - 2*wall, outer_d - 2*wall, outer_h - 2*wall]);
  // Cutout: USB_C_UART (front_x_min)
  translate([-0.5, 22.00, 6.50]) cube([wall + 1.0, 12.00, 7.00]);
  // Button: ACK_BUTTON
  translate([35.00, 15.00, outer_h - wall - 0.5]) cylinder(d=4.00, h=wall + 1.0, $fn=32);
}
