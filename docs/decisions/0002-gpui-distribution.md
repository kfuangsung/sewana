# 0002: GPUI distribution: `gpui-kit` 0.12.0 (upstream GPUI snapshot)

Status: accepted (Phase 0, 2026-12-04)

## Options

- Zed's git repository (`gpui` at a commit): newest, but unpublished, so our crates could not be
  published to crates.io.
- crates.io `gpui` 0.2.2: published, but `gpui-component` no longer builds on it.
- crates.io `gpui-kit` 0.12.0: re-exports a pinned upstream GPUI snapshot (`gpui-pre` 0.3.15),
  `gpui-base` and `gpui-component` (Apache-2.0), with matching versions.

## Decision

Depend on `gpui-kit = "=0.12.0"`, pinned exactly in the workspace `Cargo.toml`, and only from
`sewana-ui` and `sewana-app`.

- One dependency pins GPUI and the component library together, so they can't drift.
- It is on crates.io, so `sewana-ui` can be published.
- It includes Markdown rendering, syntax highlighting, virtual lists, a dock layout and
  `#[gpui::test]` support, which Phases 3 and 5 need.

Consequences:
- The toolchain is pinned to Rust 1.100.1 (`rust-toolchain.toml`), because `gpui-pre` 0.3.15 uses
  `str::trim_prefix`, stabilised after 1.98.
- Linux builds need the system packages listed in `docs/development.md` (fontconfig,
  freetype, xkbcommon, wayland, x11-xcb, vulkan).
- Upgrades happen at phase boundaries, one exact version bump at a time.
