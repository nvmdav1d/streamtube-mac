# Stream Tube macOS port — design

Date: 2026-11-29
Source: https://github.com/Avaneesh-Inamdar/Stream-Tube-Desktop (MIT, Rust + GPUI + libmpv, currently Windows/Linux)

## Intent
Run Stream Tube as a first-class Apple Silicon Mac app on macOS 27 (Golden Gate). The user's reason, in their words: a "completely native" Mac port optimized for Apple Silicon. The *why* beyond that was not given; "native" is interpreted here as: GPU-native (Metal), arm64 only, real `.app` bundle, and integrated with macOS (menu bar, media keys, Now Playing).

## Goals
- Builds and runs on arm64 macOS 27 with `cargo`, no emulation.
- Full playback path works: browse/search, play via libmpv with VideoToolbox hardware decode, SponsorBlock/DeArrow/RYD, downloads via yt-dlp.
- Mac integration: standard app menu (About, Settings ⌘,, Hide, Quit), ⌘-key shortcut equivalents of the Ctrl ones, media keys + Now Playing, display-sleep prevention during playback, `streamtube://` URL scheme, dock icon.
- Distributable `Stream Tube.app` (ad-hoc signed; Developer ID signing/notarization if a certificate is available).

## Non-goals / anti-goals
- No Swift/SwiftUI rewrite (user chose Rust UI).
- No Intel / universal binary; no macOS older than 27.
- No Mac App Store build.
- Must not fork the upstream UI code wholesale: Mac changes stay behind `cfg(target_os = "macos")` so upstream merges stay easy.
- Windows/Linux behavior must not regress.

## Constraints
- Machine: Apple Silicon, macOS 27.2.1, Rust/cargo present, only Command Line Tools installed. **Full Xcode turned out not to be required**: the build works with the Command Line Tools and stable Rust.
- `mpv`, `yt-dlp`, `ffmpeg` exist via Homebrew; libmpv is loaded at runtime via `libloading`, so a `libmpv.dylib` must be found or bundled.
- Upstream already has a macOS `objc2` dependency, so some macOS code exists; the rest is unverified.

## Approaches considered
1. **Rust + GPUI, add macOS pieces (chosen by user).** Fastest, keeps upstream parity, Metal rendering already native. Trade-off: GPUI draws its own widgets, so some controls feel slightly un-Mac.
2. SwiftUI front end over the Rust core. Best Mac feel, but a rewrite of every screen; weeks and ongoing drift from upstream. Rejected.
3. Wrap the existing app in a thin AppKit shell with native menus only. Subsumed by approach 1's "Mac integration" goal.

## Plan shape (phases)
1. **Spike/build:** clone upstream, get `cargo build --release` working on macOS; fix compile errors; app launches and renders. Needs Xcode.
2. **Playback:** libmpv discovery/loading on macOS (Homebrew path, then bundled), VideoToolbox hwdec, fullscreen/PiP behaviour, yt-dlp/ffmpeg discovery incl. `/opt/homebrew/bin`.
3. **Mac integration:** menu bar, ⌘ shortcuts, Now Playing + media keys (MediaPlayer framework via `objc2`), sleep assertion, URL scheme, minimize/close behavior.
4. **Packaging:** `.app` bundle with Info.plist (`LSMinimumSystemVersion` 27.0, `CFBundleURLTypes`), icon (.icns), bundled libmpv with rewritten install names, codesign, optional notarize, `.dmg`.

## My calls (not user-confirmed — flag to change)
- arm64 only, minimum macOS 27.0.
- Keep the port in a local working copy under this folder; not contributing upstream unless asked.
- Don't bundle yt-dlp/ffmpeg initially: find them on PATH/Homebrew, add in-app fetch for macOS later.
- Ad-hoc sign by default; Developer ID only if the user supplies a certificate.

## Left to the builder
Exact GPUI version/feature flags for macOS, which Windows-only modules need Mac stubs vs. real implementations, libmpv render-context approach on Metal, icon asset generation.

## Risks
- GPUI build may need nightly or specific Xcode/SDK versions on macOS 27.
- libmpv + GPUI Metal surface integration is the likeliest hard part (how video frames get into the GPUI window).
- Upstream is moving fast (pushed yesterday); the port may need rebasing.

## Outcome (2026-11-29)
Built and shipped as `Stream Tube.app` + `StreamTube-1.0.2-arm64.dmg`. Deviations from this design:
- GPUI's macOS crate needed 3 lines patched (`vendor/gpui-pre-macos`) to build on stable Rust; no nightly.
- libmpv's LuaJIT needs the JIT entitlements in `packaging/macos/entitlements.plist`.
- The red close button quits the app (user's choice) instead of hiding the window.
- Downloads were changed to H.264 + AAC `.mp4` (After Effects could not import VP9/AV1/Opus).
- `links::process_alive` used `/proc` and always said "running" on macOS; fixed with `kill(pid, 0)`.
- Still open: Developer ID signing and notarization; a "4K converted to H.264" download option.
