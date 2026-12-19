partdef p {
  size 60 x 24
  pin 1 at 0,12 exit left
  pin 2 at 60,12 exit right
}
part F1: p at 40,200
part F2: p at 400,200
part F3: p at 200,192
wire F1.2 -- F2.1
