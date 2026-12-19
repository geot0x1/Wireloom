partdef p {
  size 60 x 24
  pin 1 at 0,12 exit left
  pin 2 at 60,12 exit right
}
part F1: p
page "two" {
  part F2: p
  wire F1.2 -- F2.1
}
