use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};
struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("wl-view-{name}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("test.kicad_pcb"),
            r#"(kicad_pcb
 (gr_rect (start 40 30) (end 160 110) (layer "Edge.Cuts"))
 (net 1 "GND")
 (footprint "Terminal" (layer "F.Cu") (at 90 105 180)
 (property "Reference" "J2")
 (pad "1" thru_hole rect (at 0 0) (size 2 2) (net 1))
 (pad "2" thru_hole circle (at 5 0) (size 2 2) (net "+24V")))
 (footprint "USB_C" (layer "F.Cu") (at 100 31)
 (property "Reference" "J3")
 (pad "A1" smd rect (at 0 0) (size 1 1))
 (pad "B1" smd rect (at 0 1) (size 1 1))))"#,
        )
        .unwrap();
        Self(root)
    }
    fn run(&self, args: &[&str], success: bool) -> Output {
        let out = Command::new(env!("CARGO_BIN_EXE_wireloom"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            out.status.success(),
            success,
            "{args:?} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn import_rotate_and_export() {
    let f = Fixture::new("import");
    let out = f.run(&["inspect", "test.kicad_pcb", "--connectors"], true);
    assert!(String::from_utf8_lossy(&out.stdout).contains("J2 down 1=GND 2=+24V"));
    f.run(&["init", "--kicad", "test.kicad_pcb"], true);
    f.run(&["init", "--kicad", "test.kicad_pcb"], false);
    f.run(&["check", "test.wl", "--summary"], true);
    f.run(
        &[
            "build",
            "test.wl",
            "--format",
            "html,svg,pdf,png",
            "--png-width",
            "480",
            "--pdf-size",
            "a4",
        ],
        true,
    );
    let svg = fs::read_to_string(f.0.join("test.svg")).unwrap();
    assert!(svg.contains("data:image/svg+xml"));
    let png = fs::read(f.0.join("test.png")).unwrap();
    assert_eq!(&png[16..20], &480u32.to_be_bytes());
    assert!(
        fs::read(f.0.join("test.pdf"))
            .unwrap()
            .starts_with(b"%PDF-")
    );
    let out = f.run(&["export", "test.wl"], true);
    assert!(String::from_utf8_lossy(&out.stdout).contains("PCB.J2P1"));
    for view in ["harness", "schematic"] {
        f.run(&["build", "test.wl", "--view", view], true);
        let html = fs::read_to_string(f.0.join(format!("test.{view}.html"))).unwrap();
        assert!(html.contains(&format!("test.{view}.layout.json")));
    }
    f.run(&["arrange", "test.wl", "--optimize"], true);
}
#[test]
fn mapping_is_checked() {
    let f = Fixture::new("map");
    for spec in [
        "1:GND",
        "1:GND,1:SIG",
        "1:GND,3:SIG",
        "1:VCC@+24V,2:GND@GND",
    ] {
        fs::write(
            f.0.join("map.wl"),
            format!("board PCB \"test.kicad_pcb\"\nattach P: dc_supply to PCB.J2 [{spec}]"),
        )
        .unwrap();
        f.run(&["check", "map.wl"], false);
    }
}
#[test]
fn artwork_and_templates() {
    let f = Fixture::new("drawing");
    fs::write(
        f.0.join("draw.wl"),
        r#"sheet 800x500
artwork Meter 120 x 96 {
 circle 60,42 radius 34 fill white
 line 60,42 to 83,22 color blue width 4
 pins down A,B
}
template meter(id,x)
part @{id}: Meter at @{x},80
endtemplate
instantiate meter(M1,80)
instantiate meter(M2,360)
connect M1[A,B] -- M2[B,A] colors RD,BU
"#,
    )
    .unwrap();
    let out = f.run(&["export", "draw.wl"], true);
    let csv = String::from_utf8_lossy(&out.stdout);
    assert!(
        csv.contains("M1.A,M2.B") && csv.contains("M1.B,M2.A"),
        "{csv}"
    );
    f.run(&["preview", "draw.wl", "--width", "640"], true);
}

#[test]
fn views_keep_rotated_pin_identity_and_net_assertions() {
    let f = Fixture::new("views");
    let source = r#"sheet auto landscape
theme illustrated
board PCB {
 source "test.kicad_pcb"
 view top
 style illustrated
 tracks subtle
}
palette +24=#bf5121
interface power [1:0V@GND,2:+24@+24V]
attach P: dc_supply to PCB.J2 "Supply" using power
annotate PCB.J3 "USB"
"#;
    fs::write(f.0.join("power.wl"), source).unwrap();
    let out = f.run(&["expand", "power.wl"], true);
    let script = String::from_utf8_lossy(&out.stdout);
    assert!(script.contains("pin J2P2 at 452,800 exit down"), "{script}");
    assert!(script.contains("pin J2P1 at 500,800 exit down"));
    assert!(script.contains("color=#bf5121"));
    for v in ["schematic", "harness"] {
        fs::write(
            f.0.join("other.wl"),
            source.replace("style illustrated", &format!("style {v}")),
        )
        .unwrap();
        f.run(&["diff", "power.wl", "other.wl"], true);
    }
}

#[test]
fn block_mapping_matches_list_mapping() {
    let f = Fixture::new("connect");
    let source = r#"sheet 800x500
artwork Power 160 x 100 {
 icon dc_supply
 pins down A,B
}
part A: Power at 80,80
part B: Power at 400,80
"#;
    fs::write(
        f.0.join("block.wl"),
        format!("{source}connect A -- B {{\n map A:B,B:A\n colors RD,BK\n}}\n"),
    )
    .unwrap();
    fs::write(
        f.0.join("list.wl"),
        format!("{source}connect A[A,B] -- B[B,A] colors RD,BK\n"),
    )
    .unwrap();
    f.run(&["diff", "block.wl", "list.wl"], true);
}

#[test]
fn electrical_roles_survive_export_even_with_identical_colours() {
    let f = Fixture::new("identity");
    for (name, roles) in [
        ("a", "1:GND,2:VCC"),
        ("b", "1:VCC,2:GND"),
        ("c", "1:GND,2:GND"),
    ] {
        fs::write(f.0.join(format!("{name}.wl")),format!("board PCB \"test.kicad_pcb\"\npalette VCC=#123456,GND=#123456\nattach S: dc_supply to PCB.J2 [{roles}]\n")).unwrap();
    }
    let diff = f.run(&["diff", "a.wl", "b.wl"], false);
    let changes = String::from_utf8_lossy(&diff.stdout);
    assert!(
        changes.contains("S.P1:GND") && changes.contains("S.P1:VCC"),
        "{changes}"
    );
    for format in ["csv", "json"] {
        let out = f.run(&["export", "c.wl", "--format", format], true);
        let rows = String::from_utf8_lossy(&out.stdout);
        assert!(
            rows.contains("S.P1:GND") && rows.contains("S.P2:GND"),
            "{rows}"
        );
    }
}

#[test]
fn strings_are_opaque_and_macros_expand_once() {
    let f = Fixture::new("literals");
    for prefix in ["", "palette industrial\n"] {
        let script = format!(
            r#"sheet 800x500
{prefix}note N boxed {{ """
connect power here
board PCB "no-such-file"
attach fake: laptop to PCB.J2
template not a template
""" }} at 40,40
note Price text {{ "Price $$USD" }} at 40,240
"#
        );
        fs::write(f.0.join("note.wl"), script).unwrap();
        f.run(&["check", "note.wl"], true);
        let out = f.run(&["expand", "note.wl"], true);
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("connect power here") && text.contains("Price $USD"));
    }
}

#[test]
fn connection_kind_is_checked_before_layout() {
    let f = Fixture::new("compatibility");
    for (kind, r) in [
        ("laptop", "J2"),
        ("ethernet_device", "J2"),
        ("ethernet_switch", "J3"),
        ("dc_supply", "J3"),
        ("dc_suppply", "J2"),
    ] {
        let text = format!(
            "board PCB \"test.kicad_pcb\"\nrepeat i in 1..1 {{\nattach S: {kind} to PCB.{r}\n}}\n"
        );
        fs::write(f.0.join("test.wl"), text).unwrap();
        let out = f.run(&["check", "test.wl"], false);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("test.wl:3:"), "{err}");
    }
}

#[test]
fn view_in_script_uses_same_sidecar_as_cli_override() {
    let f = Fixture::new("sidecars");
    fs::write(f.0.join("panel.wl"),"board PCB \"test.kicad_pcb\"\nboard_options view=schematic\nattach P: dc_supply to PCB.J2\n").unwrap();
    f.run(&["build", "panel.wl"], true);
    f.run(&["build", "panel.wl", "--view", "illustrated"], true);
    for base in ["panel.schematic", "panel"] {
        let html = fs::read_to_string(f.0.join(format!("{base}.html"))).unwrap();
        assert!(html.contains(&format!("{base}.layout.json")));
    }
    fs::write(f.0.join("panel.schematic.layout.json"), "invalid").unwrap();
    f.run(&["check", "panel.wl"], false);
    f.run(&["build", "panel.wl", "--view", "illustrated"], true);
}

#[test]
fn lowered_errors_use_original_connect_line() {
    let f = Fixture::new("span");
    fs::write(
        f.0.join("error.wl"),
        "sheet 800x500\npalette industrial\n\nconnect M1[A,B] -- M2[B,A]\n",
    )
    .unwrap();
    let out = f.run(&["--brief", "check", "error.wl"], false);
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(errors.contains("error.wl:4:"), "{errors}");
}
