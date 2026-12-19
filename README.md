![Walkie — push-to-talk for OpenCode, with an illustration of the EP-2350 FX-MIC](docs/images/walkie.svg)

# Walkie

Hold a key, talk through a change, then read the prompt before it goes to your coding agent. Walkie is a small macOS menu bar app built in Rust with [Rune](https://github.com/anomalyco/rune). [Hex](https://github.com/anomalyco/hex) transcribes your voice locally. You choose the [OpenCode](https://opencode.ai/) session **before** you speak.

**Early prototype.** You can try dictation with your Mac’s built-in microphone today. Version 0.1.1 adds live monitoring of the physical controls over USB. Mapping them to actions is still in development. End-to-end delivery to a live session and the global shortcut need more testing.

<p align="center">
  <img src="docs/images/idle.png" width="46%" alt="Walkie in local mode, showing the FX-MIC and three controls">
  &nbsp;
  <img src="docs/images/draft.png" width="46%" alt="A sample prompt ready for review in Walkie">
</p>

*The same display before and after dictation. The laptop icon means local preview. The current UI is in German; “Entwurf” means draft.*

## Try your first recording

**Apple Silicon:** [Download Walkie for macOS](https://github.com/Skeptomenos/walkie/releases/tag/v0.1.1), unzip it, move **Walkie.app** to Applications and double-click it. Install and start [Hex](https://github.com/anomalyco/hex) first for dictation. The USB monitor works without Hex.

### Build from source

1. On a Mac, install a recent stable [Rust toolchain](https://rustup.rs/) and Xcode Command Line Tools. Install and start Hex. Walkie expects its CLI at `/opt/homebrew/bin/hex`. Set up a local transcription model and allow Hex to use your microphone.
2. Build and launch from a terminal:

   ```sh
   git clone https://github.com/Skeptomenos/walkie.git
   cd walkie
   cargo run --locked --release
   ```

3. Wait for the session search to finish. With Walkie focused, hold **Space**, say “Add a test for an empty search result,” then release. Your words replace the microphone illustration.
4. Press **Esc** to discard your first take. Releasing the key never sends a message.

The **×** hides the window. Click the microphone in the menu bar to bring it back. Right-click for window controls and **Walkie beenden** (quit).

## Address a session

For delivery, Walkie expects the OpenCode CLI at `~/.local/bin/opencode` with a running service that supports `opencode api`. Discovery is limited to `~/workspace/personal`, including nested Git repositories and worktrees. It skips archived sessions and child sessions. If the directory is absent, Walkie stays in local preview.

- **O · Refresh** — scan for sessions. Large workspaces can take a while.
- **W · Session** — cycle through destinations, or click the session title and pick a row.
- **Space · Record** — hold to dictate. The destination stays locked through review.
- **G · Send** — submit the reviewed draft to the selected session. Check the project and title first.
- **Esc · Discard** — close the picker or discard a draft.

Away from the window, try holding **Control + Option + Shift + R**. A small recording indicator appears while you speak. Return to Walkie to review the draft. If you recorded locally, discard it and select a session before recording again.

> **Privacy:** Use non-sensitive test prompts. Hex may retain dictations in its history. On send, the current OpenCode CLI transport puts the prompt in process arguments, which may be visible to local tools. Your agent may forward the text to its configured model provider. If delivery is uncertain, check the session before retrying.

## USB sensor monitor

Connect one EP-2350 running firmware 1.1.2 with a USB-C data cable. Close any other serial monitor. With Walkie idle, click the pulse icon or press **M**. Press **M** or **Esc** to return. If the device disconnects, reconnect it and reopen the panel.

Walkie sends sensor queries to the device’s MicroPython console while this panel is open. It installs no files. The dots show FX and sample slot selections. The meters show grip position and shake intensity, with the highest shake reading since opening. X, Y and Z are raw accelerometer readings. The bottom row mirrors button presses. The last release shows the approximate hold time in milliseconds. Very short taps may fall between samples.

Recording and sending are disabled in this view. The hardware’s own effects and sample playback remain active.

## The hardware behind Walkie

The goal is to pick up a [Teenage Engineering EP-2350 FX-MIC](https://teenage.engineering/store/ep-2350), squeeze the orange grip, and talk to a session without reaching for the keyboard. The illustration above shows the device that inspired the controls.

**Planned bench setup** · No hardware purchase is needed for the keyboard prototype.

- **Controls:** EP-2350 FX-MIC → USB-C **data** cable → Mac. The sensor monitor works independently of the audio connection.
- **Voice:** FX-MIC line output → coiled 3.5 mm cable → USB audio interface with a **line input** → Mac → Hex. The Sonos Line-In Adapter is the first planned test device. A headphone-only dongle cannot capture this signal.

The two connections serve different purposes. We still need to verify the adapter, button events and quiet speech against the built-in Mac microphone. See [Tingle](https://github.com/tutorintelligence/tingle) for the hardware approach that inspired this project.

## Development

```sh
cargo fmt --check
cargo build --locked
cargo test --locked
cargo clippy --locked --all-targets
bash macos/package.sh
```

The packaging script creates a local `.app` and a ZIP under `target/package.*` and prints the archive’s SHA-256 checksum.

Tests use fixtures for recording and delivery. They do not record audio or send prompts. If you [report an issue](https://github.com/Skeptomenos/walkie/issues), include your macOS and Hex versions, the input device and the steps to reproduce it. Please remove private prompts and session titles.

[MIT license](LICENSE) · Independent project, unaffiliated with Teenage Engineering.
