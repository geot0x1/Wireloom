board PCB "controllergateway.kicad_pcb"
board_title "ControllerGateway Rev1"
palette OUT=#ce4937,J16=#bf621b,E2=#bf621b,1=#2466ad,2=#bf621b,J30.L'=#ce4937,J19.-=#2466ad,J20.-=#2466ad
interface analog [1:0V@GND,2:SIG,3:+24@+24V]
interface bus [1:COM,2:B,3:A]
interface valve [1:D2,2:0V,3:D1,4:0V,5:2,6:1]
interface mains [1:N@AC_N,2:PE@Earth,3:L@AC_L]
attach J2: dc_supply to PCB.J2 "DC supply" [1:0V,2:+24]
attach J3: ethernet_switch to PCB.J3 "Ethernet 1"
attach J4: ethernet_device to PCB.J4 "Ethernet 2"
attach J6: laptop to PCB.J6 "Laptop"
attach J17: rs485_device to PCB.J17 "RS-485 A" using bus
attach J18: rs485_device to PCB.J18 "RS-485 B" using bus
repeat i in 1..2 {
 attach J${18+i}: pt100 to PCB.J${18+i} "Pt100 $i" [1:-,2:+]
}
repeat i in 1..4 {
 attach J${6+i}: digital_input to PCB.J${6+i} "Input $i" [1:ISO,2:IN]
 attach J${20+i}: relay_contact to PCB.J${20+i} "Relay ${i-1}" [1:NC,2:COM,3:NO]
}
attach J25: pressure_sensor to PCB.J25 "Pressure" using analog
attach J26: position_sensor to PCB.J26 "Position" using analog
attach J27: flow_sensor to PCB.J27 "Flow" using analog
attach J28: humidity_sensor to PCB.J28 "Humidity" using analog
attach J29: electrode to PCB.J29 "Level" [1:E1,2:E2]
attach J13: rgb_strip to PCB.J13 "RGB strip" [1:B,2:G,3:R,4:+24]
attach J15: stop_switch to PCB.J15 "Stop SW" [1:OUT,2:J16]
attach J16: relay_coil to PCB.J16 "Relay coil" [1:+,2:-]
attach J32: solenoid to PCB.J32 "Solenoid A" using valve
attach J31: solenoid to PCB.J31 "Solenoid B" using valve
attach J30: mains_switch to PCB.J30 "PSU switch" [1:L,2:L']
attach J33: spotlight to PCB.J33 "Spotlight" [1:N,2:PE@Earth,3:L]
attach J34: ac_supply to PCB.J34 "AC bus" using mains
attach J35: ac_supply to PCB.J35 "AC bus" using mains
annotate PCB.J1 "SWD"
annotate PCB.J5 "TC2030"
annotate PCB.J14 "UART"
