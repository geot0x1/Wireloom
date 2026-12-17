// A 2x20 pad header with labels wider than the pad pitch, and a few wires, some with bends.
sheet A4 landscape

connector J8 "Header" {
  style pads
  grid 2x20
  pins 1, 3, 5, 7, 9, 11, 13, 15, 17, 19, 21, 23, 25, 27, 29, 31, 33, 35, 37, 39, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 32, 34, 36, 38, 40
  label 1 "3V3", 2 "5V", 3 "SDA1", 4 "5V", 5 "SCL1", 6 "GND", 7 "GPIO4", 8 "GPIO14", 9 "GND", 10 "GPIO15",
        11 "GPIO17", 12 "GPIO18", 13 "GPIO27", 14 "GND", 15 "GPIO22", 16 "GPIO23", 17 "3V3", 18 "GPIO24",
        19 "MOSI", 20 "GND", 21 "MISO", 22 "GPIO25", 23 "SCLK", 24 "CE0", 25 "GND", 26 "CE1",
        27 "ID_SD", 28 "ID_SC", 29 "GPIO5", 30 "GND", 31 "GPIO6", 32 "GPIO12", 33 "GPIO13", 34 "GND",
        35 "GPIO19", 36 "GPIO16", 37 "GPIO26", 38 "GPIO20", 39 "GND", 40 "GPIO21"
} at 120,300

partdef top3 {
  size 96 x 40
  pin A at 16,40 exit down
  pin B at 48,40 exit down
  pin C at 80,40 exit down
}
partdef bottom2 {
  size 96 x 40
  pin A at 16,0 exit up
  pin B at 80,0 exit up
}

part S1: top3 at 200,160
part S2: bottom2 at 360,440

wire S1.A -- J8.5  [color=RD]
wire S1.B -- J8.15 [color=YE]
wire S1.C -- J8.17 [color=BK]
wire S2.A -- J8.8  [color=OG]
wire S2.B -- J8.20 [color=BU]
