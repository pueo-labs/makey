// Parametric enclosure for Fleet Lantern (Custom Carrier Variant)
// Generated from makey.project.json; preserve user edits via diff/apply.
part = "assembly"; // "assembly" | "base" | "lid"
outer_w = 62.00;
outer_d = 36.00;
outer_h = 26.00;
wall = 2.40;
split_z = 21.60;

module enclosure_shell() {
  difference() {
    cube([outer_w, outer_d, outer_h]);
    translate([wall, wall, wall])
      cube([outer_w - 2*wall, outer_d - 2*wall, outer_h - 2*wall]);
    // Cutout: USB_C_UART (front_x_min)
    translate([-0.5, 12.00, 6.50]) cube([wall + 1.0, 12.00, 7.00]);
    // Button: ACK_BUTTON
    translate([35.00, 15.00, outer_h - wall - 0.5]) cylinder(d=4.00, h=wall + 1.0, $fn=32);
  }
}

module mounting_bosses() {
  // Boss: M2_FRONT_LEFT
  translate([8.00, 8.00, wall]) difference() {
    cylinder(d=4.60, h=4.0, $fn=24);
    cylinder(d=2.20, h=4.5, $fn=24);
  }
}

if (part == "assembly") {
  enclosure_shell();
  mounting_bosses();
} else if (part == "base") {
  intersection() {
    enclosure_shell();
    cube([outer_w, outer_d, split_z]);
  }
  mounting_bosses();
} else if (part == "lid") {
  intersection() {
    enclosure_shell();
    translate([0, 0, split_z]) cube([outer_w, outer_d, outer_h - split_z]);
  }
}
