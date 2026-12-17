# Wireloom

To write a `.wl` script, read [docs/authoring.md](docs/authoring.md) first. It is much shorter than
`docs/design.md`.

## Testing during development

Work in `output/` to try the compiler while developing it. It is gitignored.

- Test diagrams (`.wl`) and their built `.html` go in `output/`.
- Our part libraries are in `output/libraries/` (naming and drawing rules in its `README.md`).
  Git does not track them.

```sh
cargo run -- build output/bk4000tg.wl
```

Automated tests must not depend on `output/`. They use their own fixtures in
`crates/wireloom/tests/fixtures/`.

## Diagrams: the layout belongs to people

People arrange sheets in the HTML viewer and save that arrangement as `<stem>.layout.json`.

- Never create, edit or delete a `.layout.json` file. Change only the `.wl` script and the libraries.
- Run `wireloom check` before `build`. It reads the layout file too.
- **N0301** means the saved layout places that element, so your `at` or `via` has no effect.
  Leave it; if it needs moving, tell the user which element and why.
- **W0302** means your change would drop a saved position or hand-drawn route. Keep the old IDs and
  wire ends where you can. Otherwise tell the user which elements they will need to arrange again
  before you build.
