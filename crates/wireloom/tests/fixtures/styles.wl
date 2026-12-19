// Explainer-sheet styling: background, banner title, tags, pairs, buses, legend, hops.
sheet 1100x700 [background=#d9f1ff]
theme installer
wire_crossings hop

title {
  title "Solar system"
  subtitle "Overview"
  style banner
  fill #1e5fb4
  color #fff
  version "1"
  date "2026-01-31"
}

partdef unit {
  size 120 x 64
  pin L  at 0,16   exit left
  pin N  at 0,48   exit left
  pin R  at 120,16 exit right
  pin RN at 120,48 exit right
}
partdef mcb {
  size 40 x 80
  pin IN  at 20,0  exit up
  pin OUT at 20,80 exit down
}
partdef lamp {
  size 40 x 24
  pin 1 at 0,12  exit left
  pin 2 at 40,12 exit right
}

part INV: unit [label="Inverter", tag, tag_fill=#fff200, label_side=up] at 80,120
part BAT: unit [label="Battery", tag, tag_fill=#ffcc00, label_side=up] at 460,120
block HSE "House" [tag, tag_fill=#9be37f, corner=round] { size 120 x 64 left IN } at 840,120

wire INV.R  -- BAT.L [color=RD, dot=both] pairs INV.RN -- BAT.N [color=BK, dot=both]
wire BAT.R  -- HSE.IN [color=RD, arrow=end]

part M1: mcb [label="MCB 1"] at 100,400
part M2: mcb [label="MCB 2"] at 200,400
part M3: mcb [label="MCB 3"] at 300,400
bus L1 [color=RD, label="Live"] { M1.IN, M2.IN, M3.IN }
wire M1.OUT -- end "Lamp" [color=BN]

part H1: lamp at 560,380
part H2: lamp at 760,460
part H3: lamp at 560,440
part H4: lamp at 860,440
wire H1.2 -- H2.1 [color=BU]
wire H3.2 -- H4.1 [color=GN]

note T1 tag [fill=#f26b6b, color=#fff] { "Live" } at 560,540
note T2 tag [fill=#222, color=#fff] { "Neutral" } at 660,540
legend LG [title="Wire colours"] { RD "Live / Traveler", BK "Neutral", BN } at 800,540

unused INV.L, INV.N, BAT.RN, M2.OUT, M3.OUT, H1.1, H2.2, H3.1, H4.2
