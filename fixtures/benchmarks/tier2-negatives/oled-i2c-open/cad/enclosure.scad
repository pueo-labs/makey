// Parametric enclosure for Modular Desk Console (Tier 2 Benchmark)
// Generated from makey.project.json; preserve user edits via diff/apply.
part = "assembly"; // "assembly" | "base" | "lid"
outer_w = 88.00;
outer_d = 54.00;
outer_h = 32.00;
wall = 2.40;
split_z = 27.60;

module enclosure_shell() {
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
}

module mounting_bosses() {
  // Boss: M25_FL
  translate([6.00, 6.00, wall]) difference() {
    cylinder(d=5.10, h=4.0, $fn=24);
    cylinder(d=2.70, h=4.5, $fn=24);
  }
  // Boss: M25_BR
  translate([82.00, 48.00, wall]) difference() {
    cylinder(d=5.10, h=4.0, $fn=24);
    cylinder(d=2.70, h=4.5, $fn=24);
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
