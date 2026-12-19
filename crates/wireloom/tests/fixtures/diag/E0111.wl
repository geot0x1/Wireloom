partdef p {
  size 60 x 24
  pin 1 at 0,12 exit left
  pin 2 at 60,12 exit right
}

part F1: p
part F2: p
part F3: p
net A { F1.1, F2.1 }
net B { F1.1, F3.1 }
