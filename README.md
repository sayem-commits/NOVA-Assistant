# NOVA — Desktop Voice Assistant

NOVA is a small Windows desktop assistant written in Rust. It listens to your
voice (or accepts typed commands), opens applications, manages a sandboxed
workspace folder, searches the web and controls system volume/media.

There are **no external downloads and no third-party crates** in the default
build: speech recognition and text-to-speech use the engine that already ships
with Windows.

---

## Requirements

| Item | Notes |
| --- | --- |
| Windows 10 / 11 | Voice mode and system control are Windows only |
| Windows PowerShell 5.1 | Included with Windows (`System32\WindowsPowerShell`) |
| English speech recognizer | Settings → Time & Language → Speech → English |
| Microphone | Only needed for voice mode |

Run `NOVA.exe --check` to verify all of the above on your machine.

## Get NOVA

Every push builds a portable executable:

1. Open the **Actions** tab → **NOVA Windows EXE Builder** → newest run.
2. Download the `NOVA-Windows-Portable` artifact.
3. Extract it and double-click `NOVA.exe`.

The artifact also contains `SHA256.txt` so you can verify the download.

## Build from source

```powershell
git clone https://github.com/sayem-commits/NOVA-Assistant.git
cd NOVA-Assistant
cargo build --release
.\target\release\nova.exe
```

The release binary is self-contained: `NOVA.exe` needs no DLLs, models or
installer.

## Usage

```
NOVA.exe           start NOVA
NOVA.exe --check   test microphone, speech recognition and voices
NOVA.exe --help    print the command list
NOVA.exe --version print the version
```

On startup NOVA asks for a mode:

```
[1] Voice control
[2] Keyboard control
[3] Show commands
[0] Exit
```

Switch at any time with `voice mode` / `keyboard mode`.

### Commands

Commands can be typed or spoken, in any case, with or without a wake word:

```
Hey Nova, what time is it?
Open the folder notes
Create a file called shopping list
Write milk, eggs and bread
Copy the file shopping list
Open folder archive
Paste
Search google for rust tutorials
Search youtube for lo-fi beats
Turn up the volume
Lock my computer
Show me my files
```

`help` prints the full command reference. A few useful ones:

| Area | Examples |
| --- | --- |
| Applications | `open chrome`, `open notepad`, `open vs code`, `open settings`, `open this pc` |
| Internet | `open youtube`, `open github`, `search google for ...`, `search youtube for ...` |
| Files | `create file report`, `read file report`, `write ...`, `rename file notes to ideas`, `delete file notes` |
| Folders | `create folder work`, `open folder work`, `go back`, `home folder`, `where am i` |
| Media | `volume up`, `volume down`, `mute volume`, `play music`, `next song` |
| System | `system information`, `battery status`, `lock computer`, `clear screen` |

NOVA understands a lot of phrasing variants ("turn it up", "show me my files",
"what's the time", "make it louder", …); see `src/commands.rs`.

## How voice input works

`src/speech.ps1` runs inside Windows PowerShell and wraps
`System.Speech.Recognition`. NOVA sends it the script over `-EncodedCommand`,
so quotes and newlines in the script can never be mangled by the Windows
command line, then talks to it with a tiny line protocol:

```
NOVA → powershell: LISTEN
powershell → NOVA: TEXT:open notepad   (or NONE / UNCLEAR / ERROR:...)
```

No network access is used. If no English recognizer or microphone is found,
NOVA explains the problem and switches to keyboard mode instead of crashing.

Speech output uses `System.Speech.Synthesis` with the installed Windows voices.

### Optional: offline Whisper engine

The repository also contains an experimental Whisper/`cpal` capture engine
(`src/voice.rs`). It is **not** part of the default build:

```powershell
cargo build --release --features whisper
```

Put `whisper-cli.exe` and `ggml-base.en.bin` next to `NOVA.exe`. If those files
are missing (or you set `NOVA_ENGINE=system`) NOVA falls back to the built-in
Windows engine automatically.

## Safety model

* All file commands are restricted to `%USERPROFILE%\NOVA Files`
  (created on first run).
* Paths are canonicalised before use, symlinks and reparse points are refused,
  and names such as `..`, `CON` or `NUL` are rejected.
* Deleting sends files to the **Recycle Bin** and always requires typing `YES`.
* Copy/move/delete go through .NET APIs, and writes refuse hard-linked files.

## Project layout

```
src/main.rs       assistant loop, command execution, Windows helpers
src/commands.rs   spoken phrase normalisation (aliases, polite prefixes)
src/voice.rs      optional cpal + Whisper engine (feature = "whisper")
src/speech.ps1    embedded Windows speech recognition worker
.github/workflows/build.yml   CI: check, test, build, smoke test, artifact
```

## Troubleshooting

| Symptom | Fix |
| --- | --- |
| Windows says "Windows protected your PC" | The EXE is unsigned: *More info* → *Run anyway* |
| `voice mode unavailable` / `ERROR: English speech recognition engine is not installed` | Settings → Time & Language → Speech → add English (United States) |
| `voice mode unavailable: No audio device` | Connect/enable a microphone, then run `NOVA.exe --check` |
| Voice mode keeps saying `No clear speech detected` | Speak right after `[LISTENING]`, 3 misses switch to keyboard mode |
| Commands are recognised but do nothing | `help` lists exact names; run `NOVA.exe --check` to confirm the engine |
| PowerShell window flashes on every answer | That is the speech bridge; a full rewrite would need the optional Whisper build |
| Antivirus quarantines the EXE | Build it yourself with `cargo build --release` |

## Development

```powershell
cargo check --all-targets     # type-check
cargo test                    # phrase normalisation tests
cargo run                     # run a debug build
```
