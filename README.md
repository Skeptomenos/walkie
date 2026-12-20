![Walkie — push-to-talk for OpenCode, with an illustration of the EP-2350 FX-MIC](docs/images/walkie.svg)

# Walkie

Walkie is a macOS menu bar app built in Rust with [Rune](https://github.com/anomalyco/rune). Squeeze the EP-2350 grip, speak, then release to insert text at the cursor in a supported editor. [Hex](https://github.com/anomalyco/hex) transcribes your voice locally. Audio and controls travel over one USB-C cable.

**Preview 0.3.1.** Walkie keeps the last ten dictations on your Mac, including original USB audio. [Local diagnostics](#local-diagnostics) run even with DBG off. Grip dictation never presses Return. In the Standard profile, pressing the orange side button once sends Return and may submit the text. To review a draft in Walkie, choose an [OpenCode](https://opencode.ai/) session and click the transcript area on the Microphone tab before speaking. Live session delivery and the global shortcut still need testing.

<p align="center">
  <img src="docs/images/idle.png" width="46%" alt="Walkie in local mode, showing the FX-MIC and three controls">
  &nbsp;
  <img src="docs/images/draft.png" width="46%" alt="A sample prompt ready for review in Walkie">
</p>

*Earlier preview before and after dictation. The laptop icon means local preview. “Entwurf” means draft.*

## Try your first recording

**Apple Silicon:** [Download Walkie for macOS](https://github.com/Skeptomenos/walkie/releases/tag/v0.3.1), unzip it, move **Walkie.app** to Applications and double-click it. Install and start [Hex](https://github.com/anomalyco/hex) first for dictation. The USB monitor works without Hex.

### Background dictation

Grip dictation works across all seven Walkie tabs in Text mode. When Walkie gains focus it remembers the last supported editor and caret observed through macOS Accessibility. Changing tabs or settings keeps that destination. After transcription, Walkie brings the editor forward and checks the window, field, cursor and a temporary in-memory fingerprint of the text before inserting. If validation fails, check **Microphone → Background draft**. Click the transcript area to append locally instead. The Control Center test field isolates gestures and pauses grip dictation. RAW remains local to Microphone.

1. Connect the EP-2350 by USB-C and start Hex. Choose **Text** in Walkie.
2. In **Settings → Background dictation**, click **Allow …** and enable Walkie under **System Settings → Privacy & Security → Accessibility**. This gives Walkie permission to insert text in other apps.
3. Click in an empty TextEdit document. Walkie can stay visible behind it on any tab. Squeeze the grip, speak, then release. Keep the cursor in place until the recording and Hex indicator disappears. Walkie inserts just this take. It never presses Return or sends the text to a session.
4. Optionally click **−** to hide Walkie. With permission granted, subsequent launches start in the menu bar. Click the microphone there to reopen the window. Right-click it to check Accessibility access.

Walkie checks the app, window, text field and available cursor information at grip-down, periodically during dictation, at release and before insertion. It rejects secure input and detected selections. macOS cannot make the final focus check and insertion atomic. Some editors do not expose cursor or selection information.

Live dictation normally posts Command-V to the same foreground process and window even when macOS cannot identify a text field. Keep the intended editor focused. If no caret is visible, Walkie cannot detect a change of editor in that window. Secure input, detected password fields and detected selections block insertion. **⌘V posted** records dispatch only. Check the destination before pasting again. Walkie never retries a posted shortcut automatically.

OpenCode composers retain the attachment-aware insertion path. Remembered targets and History still require a recognized editor. White cannot undo clipboard pastes.

Live paste uses a local clipboard provider adapted from [Hex](https://github.com/anomalyco/hex/blob/v3.8.1/src/paste/macos/promise.rs). Walkie waits up to two seconds for the first read, then keeps the dictation available for another 500 ms so a second read gets the same text. If you copy something else, that copy takes precedence. Clipboard managers can also trigger a read. Concealed items, file promises or unavailable clipboard data can prevent pasting.

The recording indicator dropdown previews all styles with synthetic peaks. Opening it does not start a recording.

If Walkie detects a change, lacks permission or cannot confirm insertion, open **Microphone → Background draft**. Check the field before copying: an unconfirmed write may have succeeded. **Copy** copies all recovered takes; **Discard** clears them. They stay in memory until discarded or the app quits, separate from the session draft. Switching apps leaves Debug and the lab buffer as configured. Hiding with **−** cancels an active window recording and disables both. RAW recording requires Walkie to have focus.

### Controls and settings

Go to **Einstellungen → Sprache** to switch between **Deutsch** (default) and **English**. Walkie remembers the interface language on this Mac. The setting leaves the Hex transcription language unchanged.

**Microphone** keeps the digital twin visible above the draft. Click a cover to slide it off or back on. **Mode** selects Text or RAW and toggles Debug. **Settings** also controls the one-take RAM buffer. **Sensors** shows grip, motion, and key events.

In **Control Center**, choose a profile and gesture. Drag an action onto one of the three highlighted side buttons, or click the action and then the button. The grip stays assigned to recording. Profiles are stored in `~/Library/Application Support/Walkie/controls-v1.json`. Existing custom mappings are preserved. **Test** simulates button gestures. Turn it off before using the buttons in another app.

The **Standard** profile uses these defaults:

- **Orange:** press once for Return in the focused editor. This can send a message. Double-press to start the experimental continuous stream and double-press again to stop. Neither double-press sends.

**Hardware limitation under investigation:** On the tested EP-2350, both USB channels stayed at the idle noise floor with the grip released. The LED pattern confirms a running stream only. If the grip stays open and the peak never rises above 8 in the first two seconds, Walkie stops with a warning. Hold the grip throughout speech for reliable dictation.
- **White:** remove the last verifiable Walkie insertion. If the editor or text has changed, Walkie may refuse the operation. It never issues a general Command-Z.
- **Gray:** insert the last transcript without recording again.
- **Hold gray for at least 520 ms and release:** start the experimental continuous USB stream. Alternatively, tap gray while holding the grip. Press gray again or click **Stop** in the Microphone view to finish. Walkie inserts the text once after processing. **Continuous** is assignable to any side button.

Single and double presses are distinguished over 280 ms. During recording, the **While dictating** assignment takes priority. The action library also includes paragraph, Tab, Escape, select all, space, copy, next profile, previous profile and unassigned. Paragraph inserts a newline directly. Copy uses the current selection in an external editor. Key events target the checked app and require Accessibility permission. In Walkie’s Microphone view the buttons act on the local draft; Send uses its locked personal OpenCode destination. Escape cancels an active USB take. For undo, Walkie keeps the last insertion and, for OpenCode, its prior text in memory until replaced or cleared.

In **Audio Lab**, use **Test signal** to preview clipping. With a buffered USB take, choose **Last recording** and compare the original against adaptive or fixed gain (0–12 dB) using Hex A/B. Gain affects only the comparison. WAV export preserves the original.

Hold the microphone icon beside the orange lever to dictate with Hex’s default input. Use the physical grip for USB audio. Click the battery icon to select Alkaline or NiMH. Walkie remembers the selection locally. Unknown shows the combined AAA voltage only. The bars and low-voltage warning are provisional estimates from unloaded readings on USB. Hover for voltage. Three consecutive critical readings trigger a warning. The thresholds have not been calibrated against battery discharge tests.

### LEDs

Select a profile, open **LEDs** and choose a state on the left. Pick a pattern, FX (red) and SAM (white) positions, speed and brightness. Changes save locally per profile. Pause freezes the illustrated preview. **Original** restores the device display; **Off** darkens both banks. Reset affects only the current profile's lights.

Grip recording blinks red by default. Continuous recording inherits the old LED setting, or starts with a chase. The other signals cover readiness, transcription, confirmed insertion, missing USB audio and a recovery draft. The preview simulates the commanded pattern. On firmware 1.1.2 we verified independent control of all four white outputs and fractional brightness on SAM 1. FX 1 did not show a distinct PWM output; use FX 2–4 for critical cues. Physical order still needs visual confirmation.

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

The **−** hides the window. Click the microphone in the menu bar to bring it back. Right-click for window controls and **Walkie beenden** (quit).

## Address a session

For delivery, Walkie expects the OpenCode CLI at `~/.local/bin/opencode` with a running service that supports `opencode api`. Discovery is limited to `~/workspace/personal`, including nested Git repositories and worktrees. It skips archived sessions and child sessions. If the directory is absent, Walkie stays in local preview.

Use **A / S / D**. Older screenshots show **O / W / G** respectively.

- **A · Refresh** — scan for sessions. Large workspaces can take a while.
- **S · Session** — cycle through destinations, or click the session title and pick a row.
- **Space · Record** — hold to dictate. The destination stays locked through review.
- **D · Send** — submit the reviewed draft to the selected session. Check the project and title first.
- **Esc · Discard** — close the picker or discard a draft.

The indicator opens to the left of the camera notch when space permits, otherwise below the menu bar. Choose **Dot matrix**, **Audio Lab** or **Red wave** in **Settings → Recording indicator**. A pale pulse scans the last USB waveform toward the left during transcription. The same display briefly lights up at the left edge: green for confirmed insertion, ivory for a posted shortcut without confirmation, orange for an error. Dot matrix draws a small check mark on success. Check History before retrying. Reduce Motion keeps the pulse still and shows the check immediately.

Away from the window, try holding **Control + Option + Shift + R**. This shortcut shows the recording light without USB levels. Return to Walkie to review the draft. If you recorded locally, discard it and select a session before recording again.

> **Privacy:** Use non-sensitive test prompts. Hex may retain dictations in its history. On send, the current OpenCode CLI transport puts the prompt in process arguments, which may be visible to local tools. Your agent may forward the text to its configured model provider. If delivery is uncertain, check the session before retrying.

## USB sensor monitor

Connect one EP-2350 running firmware 1.1.2 with a USB-C data cable. Close any other serial monitor. The microphone illustration mirrors grip travel, side buttons and both LED banks. Walkie reconnects automatically. Click the pulse icon or press **M** for details. Press **M** or **Esc** to return.

Walkie keeps the device’s MicroPython console open for sensor queries while hidden. Quit Walkie to release the port. It installs no files on the device. The dots show FX and sample slot selections. The meters show grip position and shake intensity, with the highest shake reading since opening. X, Y and Z are raw accelerometer readings. The bottom row mirrors button presses. The last release shows the approximate hold time in milliseconds. Very short taps may fall between samples.

Recording and sending are disabled in this view. The hardware’s own effects and sample playback remain active.

### USB grip dictation (experimental)

The orange bars below the microphone show the last 1.8 seconds of USB peak levels while recording. The number shows the highest peak over roughly 200 ms. White bars and **CLIP** indicate overload. The same strip stays visible while you append to a draft.

After USB setup, squeeze past 30%, speak, and release fully. The first squeeze locks the selected destination. When **Griff · Weiterreden** appears, squeeze again to append. **Esc** during recording cancels that take and preserves earlier text. Release the grip fully. **Esc** while reviewing discards the draft. **D** sends it. Space still uses Hex's regular input.

USB takes have no fixed duration. Audio stays in RAM until Stop (about 405 MB per hour before optional lab and debug copies). Available memory limits recording time. Long takes are split for Hex near quiet passages without dropping samples. Transcription starts after Stop. USB inactivity and per-request Hex timeouts still guard against stalled devices or services. Exports exceeding the RIFF size field use RF64.

Walkie pads short USB timing gaps (16 or 32 blocks) with silence for Hex only, up to 32 blocks or 0.2% of the take, whichever is greater. Larger gaps and sequence errors require manual review. Missing speech cannot be reconstructed.

### History

Walkie keeps the last ten dictations in `~/Library/Application Support/Walkie/History`, including original USB audio, text, destination app and diagnostics. These files are local and unencrypted. Select **History** to listen, copy, transcribe again, insert into the displayed editor or delete a take. The optional age limit (1, 7 or 30 days) can remove entries sooner. DBG and RAW exports are independent.

### Local diagnostics

If a dictation did not arrive as intended, select it in **History → Paste failed**. You can remove the flag. Neither action repeats a paste. Check the destination before trying again.

Walkie keeps operational events in `~/Library/Application Support/Walkie/History/Diagnostics` independently of the ten recordings. These local, unencrypted files include timestamps, app names, input statistics, text lengths, processing times, insertion methods, clipboard and cursor observations, error categories and feedback. They exclude audio, transcripts, clipboard contents, window titles and URLs. Walkie sends no diagnostics. On launch and when writing, it removes old files to keep at most 30 UTC days and 20 MB. Deleting a recording leaves these events intact. To clear them, quit Walkie and remove the Diagnostics folder.

Run `~/Applications/Walkie.app/Contents/MacOS/walkie --diagnostics` for a summary by app and method. Adjust the path if installed elsewhere. A clipboard read may come from a clipboard manager. A matching cursor movement provides evidence of delivery, but cannot prove the text was correct. The percentage counts confirmed attempts, with user flags taking precedence. Local drafts, retries and recordings without output do not count toward that percentage.

USB audio is checkpointed during recording. After interruption, the saved portion can be shorter than the take. Check the target before inserting again if delivery was uncertain. Restarting or transcribing again never sends text. Native Hex recordings provide text only.

The first USB attempt streams a WAV in memory to the running Hex desktop API with segment timestamps, Cohere Transcribe 2 and German. Enable **Timestamps in API transcripts** in Hex Labs. This requires `/opt/homebrew/bin/node` (20.3+), the installed model and the Hex SDK. For local debug builds run `npm ci --prefix macos/hex --ignore-scripts`; packaging installs the pinned SDK into the app using npm. The helper starts on demand and is reused. If unavailable, Walkie uses the Hex CLI and its selected model. Gain retries also use the CLI. Each CLI attempt removes its private temporary WAV when Hex returns.

The experimental reader runs in RAM on firmware 1.1.2 and temporarily changes audio DMA routing. Avoid disconnecting or quitting during capture. If interrupted, release the grip and power-cycle the mic before retrying. No firmware or device files are installed.

### USB audio lab

Press **L**, then **P** to opt into a one-take RAM buffer. Press **L** again to return to grip dictation. After recording, reopen the lab even with a draft present. **V** compares the original with an adaptively boosted copy (up to +12 dB) through the local Hex segment API. The comparison never replaces the draft. **W** explicitly exports the original WAV and basic JSON metadata to `~/Library/Application Support/Walkie/Debug`. The normal DBG and RAW file settings are independent.

The buffer starts off. A completed USB take replaces the previous one; RAW clears it. Press **P** again or hide/close the window to clear the buffer and report. An in-progress comparison or requested export may finish. Existing files remain on disk.

USB dictation makes at most four Hex attempts per segment: original, +9 dB, +15 dB, then peak normalization to −2 dBFS. Each retry starts from the original PCM and respects the same peak ceiling. Walkie skips duplicate gains and stops on text or operational errors. If speech remains undetected, it shows the last measured dial position and suggests a setting or a closer speaking distance. Debug JSON records each attempt. Saved WAVs and RAW mode remain unchanged.

**DBG (B)** keeps completed USB takes as WAV and JSON in `~/Library/Application Support/Walkie/Debug`. The JSON includes sensor history, packet and level statistics, rejection reasons and, when available, the local Hex result and model. Cancelled or interrupted streams are excluded. Debug defaults off and resets when the window closes.

Starting with 0.2.2 build 6, DBG also records the LED profile, commands and sampled PWM state every 1,280 samples (~23 ms). Bit 0 in each bank denotes lamp 1. Red FX 1 has no verified readback. PWM indicates electrical drive, not visible light. The matching `.events.jsonl` records LED changes around the stream and for up to two seconds after delivery. Its `delivery` row includes the outcome and timestamped routing checks: application bundle IDs, process IDs, temporary window hashes, field and caret comparisons, insertion method and errors. Missing observations are unknown. Window hashes are diagnostic hints only. These events omit titles, URLs, editor text and clipboard contents. The main JSON still contains the transcript.

**RAW (R)** toggles while idle. Each take saves an unprocessed mono 56,250 Hz 16-bit WAV in `~/Library/Application Support/Walkie/Raw` without calling Hex. With DBG enabled, the JSON sits beside that WAV. **D** submits the WAV attachment and its local path to the selected personal session. [OpenCode V2](https://opencode.ai/docs/attachments) excludes audio from model input; local tools can use the path. **Esc** clears the draft. Saved files remain until manually deleted, including after sending or discarding.

Press **L** or click the vertical bars to sample the EP-2350's digital output on firmware 1.1.2. Only peak and mean-square measurements cross USB alongside the controls. The plot shows sampled peaks, not continuous audio. Brief transients can be missed. No recording is saved.

Hold the grip, speak, release, then click **A merken** to keep the first peak as a reference. Repeat at the same distance. The difference is the second peak minus the first in dB. **Zurücksetzen** clears both. **L** or **Esc** exits. This experiment does not change Hex's recording input.

## The hardware behind Walkie

The goal is to pick up a [Teenage Engineering EP-2350 FX-MIC](https://teenage.engineering/store/ep-2350), squeeze the orange grip, and talk to a session without reaching for the keyboard. The illustration above shows the device that inspired the controls.

**Alternative analog test setup** · USB grip dictation already carries audio and controls over one cable. The following comparison is optional.

- **Controls:** EP-2350 FX-MIC → USB-C **data** cable → Mac. The sensor monitor works independently of the audio connection.
- **Voice:** FX-MIC line output → coiled 3.5 mm cable → USB audio interface with a **line input** → Mac → Hex. The Sonos Line-In Adapter is the first planned test device. A headphone-only dongle cannot capture this signal.

The two connections serve different purposes. We still need to verify the adapter, button events and quiet speech against the built-in Mac microphone. See [Tingle](https://github.com/tutorintelligence/tingle) for the hardware approach that inspired this project.

## Development

Walkie limits each OpenCode CLI call to 15 seconds. If a send times out, check the selected session before sending again. Walkie keeps the draft and never retries a send automatically. The local Hex helper has a 22-second host timeout. If it stops responding, Walkie discards the helper and falls back to the CLI. Each file transcription has a 30-second CLI timeout.

```sh
bash macos/check.sh
```

Packaging runs these checks automatically. The tests use fixtures. For a live check, squeeze the grip, dictate, release, and confirm a second take appends to the same draft. Then hold the grip for over a minute and verify speech on both sides of the one-minute mark. Test Return only in a disposable local editor.

```sh
bash macos/package.sh
```

The packaging script creates a local `.app` and a ZIP under `target/package.*` and prints the archive’s SHA-256 checksum.

Tests use fixtures for recording and delivery. They do not record audio or send prompts. If you [report an issue](https://github.com/Skeptomenos/walkie/issues), include your macOS and Hex versions, the input device and the steps to reproduce it. Please remove private prompts and session titles.

## Ideas for later

- **Optional voice commands:** Hold an assigned side button while squeezing the grip to speak a command such as “new paragraph.” With the grip alone, Walkie would still transcribe those words literally. This is an idea for a future version.

[MIT license](LICENSE) · Independent project, unaffiliated with Teenage Engineering.
