## Visuals, Art & 2.5D Presentation

- **Lazy-load art rules:** Do NOT read `ART_SPEC.md` during core logic, combat, worldgen, or test tasks. Load `@ART_SPEC.md` ONLY when modifying visuals, silhouettes, shading, bloom, or isometric billboards.
- **Quarantine `src/core`:** Visual tasks must NEVER touch `src/core/` (pure rules, hit math, grid compilation) or physics colliders (`avian2d`). All presentation lives strictly in `src/fx.rs` (or `src/fx/*`), `src/view.rs`, and `tools/`.
- **Scope edits in `src/fx.rs`:** Never read or rewrite the entire `src/fx.rs` file for a single-entity tweak. Use `Grep` to find the target entity's draw function, read only that line range, and patch it with `Edit` (leave unrelated entities untouched).
- **2.5D invariants:** Keep entity origin `(0, 0)` at the ground-contact center of its shadow ellipse, sort strictly by ground-contact screen Y, and lift beams/impacts to body height in presentation only—never alter 2D simulation coordinates.
- **Low-token verification:** Do not run `AETHER_SMOKE` or feed full-resolution screenshots for minor visual tweaks. Verify against a cropped `512x512` contact sheet (`#2b362e` background) and finish with `cargo check` before `/clear`.
