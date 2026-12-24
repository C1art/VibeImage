# CLAUDE.md

**What belongs in this file:** only high-level information and rules that apply to the whole project: its description, stack, architecture, code and format conventions, commands, testing, and version control.

Every line must be true and useful at any stage of development, from an empty folder to a nearly finished project. If a line would stop being true as work progresses, it does not belong here.

- Never write about individual features, scope, phases, timelines, progress, plans, ideas, or current-task decisions, even when I mention them while asking for a change to this file (e.g. "[feature] is out of scope", "phases 1-3 complete"). Keep these in the conversation unless I name a file for them.
- Keep this file short: use the fewest lines and words that still leave each rule explicit and useful. Merge or replace overlapping lines instead of adding new ones.
- Keep every line objective and consistent with the rest of the file. State the general rule, not the task or conversation that prompted it.

## Project

VibeImage: a light, fast image viewer for Windows 11 with a layer-based editor for basic image editing and combining images. It is a viewer first: opening an image should feel as fast as or faster than the Windows image viewer, and the editor loads only on request.

Priorities, in order: fast startup and low resource use, clean modern UI, features.

## Stack

- Rust stable, edition 2024, target `x86_64-pc-windows-msvc`
- UI: `winit` + `egui` (`egui-winit`, `egui-wgpu`), without `eframe`, so the app controls its own startup order
- GPU: `wgpu` (DX12, Vulkan fallback), WGSL shaders
- Image formats: `image`; Windows Imaging Component (WIC) for HEIC, AVIF and camera RAW
- Pixel work: `rayon`, `fast_image_resize`
- AI models: `rten` (ONNX), downloaded on demand after asking, run locally
- Concurrency: `crossbeam` channels
- Persistence: `serde` + `serde_json`
- Windows APIs: `windows` crate, `cfg(windows)` only
- Update check: `ureq` against the GitHub Releases API, `semver`
- Installer: Inno Setup 6; exe icon and version info via `embed-resource`

## Structure

Cargo workspace:

- `crates/app/` — entry point, window, UI, input, OS integration; editor UI in `app/src/editor/`
- `crates/style/` — the look and controls shared with the other Vibe apps; knows nothing about images or this app
- `crates/render/` — draws images to the screen with `wgpu`; shaders in `render/shaders/*.wgsl`
- `crates/compose/` — turns a document into final pixels on the CPU
- `crates/document/` — layers, edits, undo, and the layered project format (pure logic, no file I/O)
- `crates/cutout/` — tells the subject of an image from its background, by color or with an AI model
- `crates/codec/` — decodes and encodes image files, including metadata
- `crates/pixels/` — shared pixel buffer, color and geometry types
- `crates/library/` — settings and recent files in `%APPDATA%\VibeImage`
- `crates/update/` — update check and verified downloads
- `installer/` — Inno Setup script
- `.github/workflows/windows-ci.yml` — builds, lints and tests on Windows
- `tests/fixtures/` — small images for tests
- `docs/SPEC.md` — checklist of features that are done or in progress, never plans; check it before feature work and update it in the same commit

## Commands

- Run: `cargo run -p app [-- <file>]` (the binary is `vibeimage.exe`)
- Release build: `cargo build --release`
- Installer: `iscc installer/vibeimage.iss` (after a release build, Windows only)
- Format: `cargo fmt --all`
- Lint: `cargo clippy --workspace --all-targets -- -D warnings`
- Test: `cargo test -p <crate>` or `cargo test --workspace`
- Startup benchmark: `cargo test --release -p app startup -- --ignored --nocapture` (only Windows results on a real GPU count)
- Linux must also build and pass tests, for development only. It doesn't compile `cfg(windows)` code, so never report Windows behavior or startup speed as verified from Linux; rely on Windows CI or ask the user to run it.

After every change: format, lint, test the changed crate. Test the whole workspace before committing.

## Architecture rules

- Dependencies always flow downwards. `app` is at the top and `pixels` at the bottom; `codec` and `render` never depend on `document` or `compose`.
- **Startup:** image decoding and GPU setup run in parallel. Nothing that the first image doesn't need runs before it is on screen. Run the startup benchmark after changing anything on this path.
- **Threads:** the UI thread never decodes, encodes, composes, does file or network I/O, or blocks on a channel. Workers report back over channels, and results for an image or edit that is no longer current are discarded.
- **Idle:** repaint only on input, animation or new results.
- **Editing:** edits never alter a layer's original pixels, and every edit can be undone.
- **Output:** saved and exported pixels come from `compose`, never from the GPU. The GPU only handles display.
- **Color:** apply embedded ICC profiles and EXIF orientation. Alpha is straight in `pixels` and `document`, and premultiplied only inside `compose` and `render`.
- **Saving:** write to a temp file, verify it, then rename. Never overwrite a source image without the user's explicit choice, and tell the user before saving loses layers, quality or metadata.
- **Untrusted files:** corrupt or oversized input yields an error, never a panic, hang or unbounded allocation.
- **Persisted files:** settings and project files are versioned; new fields use `#[serde(default)]`, and breaking changes add a migration.
- **Errors:** one error enum per crate. No `unwrap`/`expect` outside tests unless the invariant is local and obvious.
- **Unsafe:** keep it behind safe APIs; every `unsafe` block has a `// SAFETY:` comment.

## Code style

- `rustfmt` defaults, Clippy clean.
- Idiomatic Rust: iterators, `?`, enums over boolean flags, newtypes for units and coordinate spaces, borrow over clone.
- Descriptive names over comments; comment only *why*. Doc comments only where behavior isn't obvious from the name and types.
- Files stay single-purpose. Aim for under 500 lines; go over only when splitting would separate code that belongs together.

## Testing

- Test what can break in non-obvious ways: blending, transforms, undo and redo, color and orientation, project round trips, migrations.
- Compare `compose` output with reference images in `tests/fixtures/`. Never regenerate a reference just to make a test pass.
- Don't test UI layout, trivial accessors, derived impls or third-party behavior. One test per behavior.
- Tests needing a GPU, a display or optional Windows codecs are `#[ignore]`.
- Never weaken, skip, or delete a test to make it pass. If a check fails and you can't fix it, say so.

## Working in this repo

- Grep/Glob first, then read only what you need to understand the code you're changing and what depends on it.
- Targeted edits; never rewrite a whole file for a small change. Don't reread a file you just edited.
- Keep changes small and on what was asked.
- If a request could reasonably mean two different things, ask before starting.
- Don't add, remove, or upgrade dependencies without asking.

## Branches and pushing

Branches flow `main` <- `dev` <- sub-branches.

- Commit and push at your own discretion on `dev` and sub-branches. Never commit, push, or merge to `main`/`master`.
- Be conservative: one commit per complete, working change, not per edit or small fix-up.
- Push finished work in batches, not after every commit, to avoid needless load on the remote and its CI.
- Release only when asked: raise the version in `Cargo.toml` on `dev` if it is already released, then open a pull request from `dev` into `main` titled `release: vX.Y.Z`. The user merges it, and CI tags and publishes the release.
- Never force-push or commit secrets.

## Commits

[Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/): `<type>(<scope>): <description>` — imperative, lowercase, no trailing period.

- Types: `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`, `chore`, `style`
- Scope is the crate name: `fix(codec): handle empty input`
- Breaking changes: `!` after the scope and a `BREAKING CHANGE:` footer
