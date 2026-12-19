// Test fixture: a small sensor harness.
import "parts.wlib"

sheet A3 landscape
connector_view mating

title {
  title    "Αντλιοστάσιο Π-3 — Πλεξούδα αισθητήρων"
  subtitle "Pump station P-3 — sensor harness"
  logo     "assets/logo.svg"
  version  "1.2"
  date     "2026-12-16"
  page     "1/3"
  author   "Wireloom"
}

connector X1 "ECU main connector" {
  grid  2x5
  pins  A1..A5, B1..B5
  exit  right
  label A1 "+24V IN", A2 "GND", B4 "IN4 pressure", B5 "IN5 level"
}

connector X2 "Sensor harness plug" {
  grid  2x3
  pins  1..6
  exit  both          // inline connector: wires on both sides
  view  rear
  label 1 "+24V", 2 "0V", 3 "SIG P", 4 "SIG L"
}

part F1: fuse         [label="5A T"]
part B1: sensor_3wire [label="Πίεση / Pressure PT-101"]
part B2: sensor_3wire [label="Στάθμη / Level LT-201"]

// point-to-point wires
wire X1.A1 -- F1.1   [color=RD, gauge=1.0, label="Τροφοδοσία / Supply"]
wire X1.B4 -- X2.3   [color=BU, gauge=0.5, label="Σήμα πίεσης / Pressure"]
wire X1.B5 -- X2.4   [color=VT, gauge=0.5, label="Σήμα στάθμης / Level"]
wire X2.3  -- B1.OUT [color=BU, gauge=0.5]
wire X2.4  -- B2.OUT [color=VT, gauge=0.5]

// spliced nets
net "+24V DC" [color=RD, gauge=0.75] {
  F1.2, X2.1
  B1.V+
  B2.V+ [color=RD/WH]
}

net GND [color=BK, gauge=0.75] {
  X1.A2, X2.2, B1.0V, B2.0V
}

note N1 warning [attach=X1] {
  """
  ΠΡΟΣΟΧΗ: Αποσυνδέστε την τροφοδοσία 24V πριν από οποιαδήποτε εργασία.
  WARNING: Disconnect the 24V supply before servicing.
  F1 must be a 5A slow-blow (T) fuse.
  """
}

unused X1.A3..A5, X1.B1..B3, X2.5..6
