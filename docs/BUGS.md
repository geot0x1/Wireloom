# Known bugs

Found on 2026-12-16 by reading the source at commit `8fbbda1` (branch `feature/installer-sheets`).
Bugs 1–8 were reproduced by running them. Bug 9 comes from reading the code only.
Bug 4 is fixed; the others are not. When they were found, `cargo test` and
`cargo clippy --all-targets` reported no failures, so no existing test covered them.

Line numbers refer to commit `8fbbda1`.

| #   | Bug                                                       | Effect          | Area             |
| --- | --------------------------------------------------------- | --------------- | ---------------- |
| 1   | Double-click does not reset a hand-drawn wire             | Wrong behaviour | Viewer           |
| 2   | Dragging a module leaves its splices behind               | Wrong behaviour | Lowering, viewer |
| 3   | A nested module placed with `at` can be overlapped        | Wrong output    | Lowering         |
| 4   | ~~Paths starting with `../..` resolve wrongly~~ (fixed)   | Build fails     | Loader           |
| 5   | `key left` and `key right` draw the key at the bottom     | Wrong output    | Renderer         |
| 6   | Syntax error at end of file can panic on non-ASCII text   | Crash           | Parser           |
| 7   | Non-breaking space indentation in a `"""` string panics   | Crash           | Parser           |
| 8   | A very large `grid` overflows                             | Crash           | Lowering         |
| 9   | `--layout` does not change the viewer's suggested name    | Lost edits      | CLI              |

Bugs 1–3, 6 and 7 can happen in normal use.

## 1. Double-click does not reset a hand-drawn wire

**Where:** [viewer.js:391](../crates/wl-render/viewer/viewer.js#L391) (`pointerdown`),
[viewer.js:417](../crates/wl-render/viewer/viewer.js#L417) (`dblclick`)

**Reproduce:** build this, then double-click the middle vertical segment of the wire.

```
connector A { pins 1 }
connector B { pins 1 } at 500,300
wire W: A.1 -- B.1 via 300,0, 300,0
```

**Expected:** the wire returns to the automatic route.
**Actual:** nothing changes. Tested in headless Edge.

**Cause:** pressing on a movable segment calls `svg.setPointerCapture`, so the `dblclick` event is
sent to the `<svg>` element. `e.target.closest(".wire")` then finds nothing.

**Suggested fix:** capture the pointer only once it has moved, or find the wire with
`document.elementFromPoint` in the `dblclick` handler.

## 2. Dragging a module leaves its splices behind

**Where:** [lower.rs:1633](../crates/wl-core/src/lower.rs#L1633) (`add_net`),
[viewer.js:291](../crates/wl-render/viewer/viewer.js#L291) (`moveGroup`)

**Reproduce:** build this, then drag connector `U/A` sideways.

```
module M {
  connector A { pins 1 }
  connector B { pins 1 }
  connector C { pins 1 }
  net N { A.1 B.1 C.1 }
}
use U : M at 100,100
```

**Expected:** the whole module moves, including the splice dot `U/N#1`.
**Actual:** the three connectors move and the splice stays where it was.

**Cause:** the splice node is created with `Placement::default()`, so it belongs to no group.

**Suggested fix:** give the splice the group of the module it is in (`cx.cx.group`), with no `at`.
Check that hand-drawn routes to the splice also move with the module.

## 3. A nested module placed with `at` can be overlapped

**Where:** [lower.rs:740](../crates/wl-core/src/lower.rs#L740) (`lower_use`)

**Reproduce:**

```
module Inner { connector C { pins 1, 2 } }
module Outer {
  use I : Inner at 0,150
  connector D { pins 1, 2 }
}
use O : Outer at 100,100
```

**Expected:** `D` is stacked below `C`.
**Actual:** `C` is drawn at y = 250 with height 100, and `D` at y = 260, on top of it.

**Cause:** `next_y += used` adds only the inner module's height and ignores where it was placed.

**Suggested fix:** set `next_y` to the larger of its current value and the inner module's local
`y` plus its height.

## 4. Paths starting with `../..` resolve wrongly

**Fixed.** `normalize` now pops only a name, and keeps every other `..`. The loader tests
`normalize_keeps_every_leading_parent_dir` and `normalize_removes_a_parent_dir_after_a_name` cover it.

**Where:** [loader.rs:52](../crates/wl-core/src/loader.rs#L52) (`normalize`)

**Reproduce:** from a folder three levels below a script, run:

```sh
wireloom check ../../../root.wl
```

**Expected:** the script is read.
**Actual:** `E0109: cannot read ..\root.wl`.

**Cause:** for a second leading `..`, `out.pop()` removes the first `..` and returns `true`.
The same function handles `import` and image paths, so those are affected too.

**Suggested fix:** pop only when the last component of `out` is a normal name. Otherwise push `..`.

## 5. `key left` and `key right` draw the key at the bottom

**Where:** [svg.rs:389](../crates/wl-render/src/svg.rs#L389) (`write_face`)

**Reproduce:**

```
connector X {
  grid 1x2
  pins 1, 2
  style face
  key left
}
```

**Expected:** the key is on the left side.
**Actual:** the key is at the bottom. No diagnostic is shown.

**Cause:** only `Dir::Up` is handled separately; every other side is drawn as `down`.

**Suggested fix:** draw all four sides, or reject `left` and `right` with `E0113`.

## 6. Syntax error at end of file can panic on non-ASCII text

**Where:** [parser.rs:40](../crates/wl-syntax/src/parser.rs#L40) (`syntax_diagnostic`)

**Reproduce:** save this as a file that ends right after the last Greek letter, with no closing
quote and no final newline.

```
title { title "Τίτ
```

**Expected:** an `E0001` syntax error.
**Actual:** a panic in `ariadne`: `end byte index 20 is not a char boundary`.

**Cause:** the empty span at end of file is widened to `src.len() - 1 .. src.len()`, which starts
inside a multi-byte character.

**Suggested fix:** start the span at the last character boundary, for example
`src.char_indices().next_back()`.

## 7. Non-breaking space indentation in a `"""` string panics

**Where:** [parser.rs:639](../crates/wl-syntax/src/parser.rs#L639) (`dedent`)

**Reproduce:** a note where one line is indented with a normal space and the next with a
non-breaking space (U+00A0, shown here as `~`). Text pasted from a document can contain these.

```
note n info {
"""
 one
~two
"""
}
```

**Expected:** the note is compiled.
**Actual:** a panic: `start byte index 1 is not a char boundary`.

**Cause:** indentation is measured in bytes over all Unicode whitespace, then used to slice every
line.

**Suggested fix:** count only spaces and tabs as indentation, or count and remove characters
instead of bytes.

## 8. A very large `grid` overflows

**Where:** [lower.rs:1029](../crates/wl-core/src/lower.rs#L1029) (`lower_connector`)

**Reproduce:**

```
connector X {
  grid 70000x70000
  pins 1
}
```

**Expected:** an `E0106` error.
**Actual:** in a debug build, a panic: `attempt to multiply with overflow`. A release build does
not check overflow, so the cavity count in the check wraps around (not run).

**Suggested fix:** use `checked_mul`, or limit the grid size.

## 9. `--layout` does not change the viewer's suggested name

**Where:** [main.rs:185](../crates/wireloom/src/main.rs#L185) (`build`)

**Not reproduced; from reading the code.** After `wireloom build a.wl --layout other.json`, the
viewer's **Save layout** still suggests `a.layout.json`. If the user accepts that name and builds
again with `--layout other.json`, the saved changes are not used.

**Suggested fix:** pass the file name of the `--layout` argument to the viewer.
