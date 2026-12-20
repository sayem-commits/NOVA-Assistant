use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

#[cfg(windows)]
use std::os::windows::fs::MetadataExt;

mod commands;

#[cfg(feature = "whisper")]
mod voice;

// ====================================================
// NOVA DESKTOP ASSISTANT
// ====================================================

const SPEECH_SCRIPT: &str = include_str!("speech.ps1");

const TALK_SCRIPT: &str = r#"
Add-Type -AssemblyName System.Speech
$speaker = New-Object System.Speech.Synthesis.SpeechSynthesizer
$speaker.Volume = 90
$speaker.Rate = 1
try { $speaker.Speak($env:NOVA_MESSAGE) }
finally { $speaker.Dispose() }
"#;

/// Forces PowerShell to emit UTF-8 so the parent process can read it.
const UTF8_OUTPUT: &str =
    "[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding -ArgumentList $false";

struct Nova {
    home: PathBuf,
    current: PathBuf,
    selected: Option<PathBuf>,
    clipboard: Option<(PathBuf, bool)>,
    voice_mode: bool,
    speak_enabled: bool,
}

// ====================================================
// SPEECH LISTENER
// ====================================================

struct Listener {
    process: Child,
    reader: BufReader<std::process::ChildStdout>,
}

impl Listener {
    fn new() -> Result<Self, String> {
        let mut child = powershell_script(SPEECH_SCRIPT)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;

        let output = child.stdout.take()
            .ok_or("Cannot open voice output")?;

        let mut reader = BufReader::new(output);

        let mut line = String::new();

        reader.read_line(&mut line)
            .map_err(|e| e.to_string())?;

        if line.trim() != "READY" {
            let _ = child.kill();
            let _ = child.wait();

            return Err(format!(
                "Voice engine unavailable: {}",
                line.trim()
            ));
        }

        Ok(Self {
            process: child,
            reader,
        })
    }

    fn listen(&mut self) -> Result<Option<String>, String> {
        let input = self.process.stdin.as_mut()
            .ok_or("Voice engine stopped")?;

        writeln!(input, "LISTEN")
            .map_err(|e| e.to_string())?;

        input.flush()
            .map_err(|e| e.to_string())?;

        let mut line = String::new();

        let size = self.reader.read_line(&mut line)
            .map_err(|e| e.to_string())?;

        if size == 0 {
            return Err("Voice engine disconnected".into());
        }

        let line = line.trim();

        if let Some(text) = line.strip_prefix("TEXT:") {
            return Ok(Some(text.to_string()));
        }

        if line.starts_with("ERROR:") {
            return Err(line.to_string());
        }

        Ok(None)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// A voice input engine. The built-in Windows engine is always available and
/// needs no downloads; the optional Whisper engine is used when NOVA was
/// compiled with `--features whisper` and its model files are present.
enum Engine {
    BuiltIn(Listener),

    #[cfg(feature = "whisper")]
    Whisper(voice::Listener),
}

impl Engine {
    fn new() -> Result<Self, String> {
        #[cfg(feature = "whisper")]
        {
            let prefer_system = env::var("NOVA_ENGINE")
                .map(|value| value.eq_ignore_ascii_case("system"))
                .unwrap_or(false);

            if !prefer_system {
                match voice::Listener::new() {
                    Ok(listener) => return Ok(Self::Whisper(listener)),

                    Err(reason) => {
                        println!("Offline AI voice unavailable: {}", reason);
                        println!("Using the built-in Windows speech engine.");
                    }
                }
            }
        }

        Listener::new().map(Self::BuiltIn)
    }

    fn listen(&mut self) -> Result<Option<String>, String> {
        match self {
            Self::BuiltIn(listener) => listener.listen(),

            #[cfg(feature = "whisper")]
            Self::Whisper(listener) => listener.listen(),
        }
    }
}

// ====================================================
// WINDOWS FUNCTIONS
// ====================================================

fn windows_dir() -> PathBuf {
    PathBuf::from(
        env::var_os("SystemRoot")
            .unwrap_or_else(|| r"C:\Windows".into())
    )
}

fn system_program(name: &str) -> PathBuf {
    windows_dir().join("System32").join(name)
}

fn powershell() -> Command {
    Command::new(
        system_program(r"WindowsPowerShell\v1.0\powershell.exe")
    )
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    let mut output = String::with_capacity((input.len() + 2) / 3 * 4);

    for chunk in input.chunks(3) {
        let first = chunk[0] as u32;
        let second = chunk.get(1).copied().unwrap_or(0) as u32;
        let third = chunk.get(2).copied().unwrap_or(0) as u32;

        let block = (first << 16) | (second << 8) | third;

        output.push(TABLE[(block >> 18) as usize & 0x3F] as char);
        output.push(TABLE[(block >> 12) as usize & 0x3F] as char);

        output.push(if chunk.len() > 1 {
            TABLE[(block >> 6) as usize & 0x3F] as char
        } else {
            '='
        });

        output.push(if chunk.len() > 2 {
            TABLE[block as usize & 0x3F] as char
        } else {
            '='
        });
    }

    output
}

/// Encodes a script the way `powershell.exe -EncodedCommand` expects it.
///
/// Passing scripts through `-Command` makes Windows rewrite every quote on
/// the command line, which breaks multi-line scripts that contain " or '.
/// The encoded form is handed over untouched.
fn encode_script(script: &str) -> String {
    let utf16: Vec<u8> = script
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();

    base64_encode(&utf16)
}

fn powershell_script(script: &str) -> Command {
    let mut command = powershell();

    command
        .arg("-NoProfile")
        .arg("-NonInteractive")
        .arg("-EncodedCommand")
        .arg(encode_script(script));

    command
}

fn ps_output(script: &str) -> String {
    let script = format!("{}\n{}", UTF8_OUTPUT, script);

    match powershell_script(&script).output() {
        Ok(result) if result.status.success() => {
            String::from_utf8_lossy(&result.stdout)
                .trim()
                .to_string()
        }

        _ => "Information unavailable".to_string(),
    }
}

fn talk(text: &str) {
    let _ = powershell_script(TALK_SCRIPT)
        .env("NOVA_MESSAGE", text)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn user_name() -> String {
    env::var("USERNAME").unwrap_or_else(|_| "Siam".to_string())
}

fn greeting() -> String {
    format!("Hello {}. How can I help you?", user_name())
}

fn respond(nova: &Nova, message: &str) {
    println!("\nNOVA > {}", message);

    if nova.speak_enabled {
        talk(message);
    }
}

fn input(prompt: &str) -> Option<String> {
    print!("{}", prompt);
    io::stdout().flush().ok()?;

    let mut result = String::new();

    if io::stdin().read_line(&mut result).ok()? == 0 {
        return None;
    }

    Some(result.trim().to_string())
}

fn confirm(action: &str) -> bool {
    println!("\nCONFIRM: {}", action);

    matches!(
        input("Type YES to continue: "),
        Some(value) if value == "YES"
    )
}

// ====================================================
// APPLICATION LAUNCHER
// ====================================================

fn start_program(path: &Path, args: &[&str]) -> bool {
    Command::new(path)
        .args(args)
        .stdin(Stdio::null())
        .spawn()
        .is_ok()
}

fn system_app(name: &str) -> bool {
    start_program(&system_program(name), &[])
}

fn installed(paths: &[PathBuf]) -> bool {
    for path in paths {
        if path.is_file() && start_program(path, &[]) {
            return true;
        }
    }

    false
}

fn explorer(args: &[&str]) -> bool {
    start_program(&windows_dir().join("explorer.exe"), args)
}

fn open_application(name: &str) -> bool {
    let pf = PathBuf::from(
        env::var_os("ProgramFiles").unwrap_or_default()
    );

    let pf86 = PathBuf::from(
        env::var_os("ProgramFiles(x86)").unwrap_or_default()
    );

    let local = PathBuf::from(
        env::var_os("LOCALAPPDATA").unwrap_or_default()
    );

    match name {
        "notepad" | "note pad" => system_app("notepad.exe"),

        "calculator" | "calc" => system_app("calc.exe"),

        "paint" => system_app("mspaint.exe"),

        "task manager" => system_app("taskmgr.exe"),

        "control panel" => system_app("control.exe"),

        "command prompt" | "cmd" => system_app("cmd.exe"),

        "system information" => system_app("msinfo32.exe"),

        "disk cleanup" => system_app("cleanmgr.exe"),

        "magnifier" => system_app("magnify.exe"),

        "on screen keyboard" => system_app("osk.exe"),

        "explorer" | "file explorer" => explorer(&[]),

        "settings" => explorer(&["ms-settings:"]),

        "display settings" => explorer(&["ms-settings:display"]),

        "sound settings" => explorer(&["ms-settings:sound"]),

        "bluetooth settings" => explorer(&["ms-settings:bluetooth"]),

        "network settings" => explorer(&["ms-settings:network"]),

        "wifi settings" => explorer(&["ms-settings:network-wifi"]),

        "battery settings" => explorer(&["ms-settings:batterysaver"]),

        "startup apps" => explorer(&["ms-settings:startupapps"]),

        "personalization" => explorer(&["ms-settings:personalization"]),

        "downloads" => explorer(&["shell:Downloads"]),

        "documents" => explorer(&["shell:Personal"]),

        "desktop" => explorer(&["shell:Desktop"]),

        "pictures" => explorer(&["shell:My Pictures"]),

        "recycle bin" => explorer(&["shell:RecycleBinFolder"]),

        "this pc" => explorer(&["shell:MyComputerFolder"]),

        "device manager" => start_program(
            &system_program("mmc.exe"),
            &["devmgmt.msc"],
        ),

        "chrome" | "google chrome" => installed(&[
            pf.join(r"Google\Chrome\Application\chrome.exe"),
            pf86.join(r"Google\Chrome\Application\chrome.exe"),
            local.join(r"Google\Chrome\Application\chrome.exe"),
        ]),

        "edge" | "microsoft edge" => installed(&[
            pf86.join(r"Microsoft\Edge\Application\msedge.exe"),
            pf.join(r"Microsoft\Edge\Application\msedge.exe"),
        ]),

        "vs code" | "visual studio code" | "code" => installed(&[
            local.join(r"Programs\Microsoft VS Code\Code.exe"),
            pf.join(r"Microsoft VS Code\Code.exe"),
        ]),

        "vlc" => installed(&[
            pf.join(r"VideoLAN\VLC\vlc.exe"),
            pf86.join(r"VideoLAN\VLC\vlc.exe"),
        ]),

        "music player" => installed(&[
            pf.join(r"Windows Media Player\wmplayer.exe"),
            pf86.join(r"Windows Media Player\wmplayer.exe"),
        ]),

        "firefox" => installed(&[
            pf.join(r"Mozilla Firefox\firefox.exe"),
            pf86.join(r"Mozilla Firefox\firefox.exe"),
        ]),

        "spotify" => installed(&[
            local.join(r"Spotify\Spotify.exe"),
            PathBuf::from(
                env::var_os("APPDATA").unwrap_or_default()
            ).join(r"Spotify\Spotify.exe"),
        ]),

        "google" => open_url("https://www.google.com"),

        "youtube" | "you tube" => open_url("https://www.youtube.com"),

        "github" | "git hub" => open_url("https://github.com"),

        "facebook" => open_url("https://www.facebook.com"),

        "instagram" => open_url("https://www.instagram.com"),

        "gmail" => open_url("https://mail.google.com"),

        "chatgpt" | "chat gpt" => open_url("https://chatgpt.com"),

        "whatsapp" => open_url("https://web.whatsapp.com"),

        "wikipedia" => open_url("https://www.wikipedia.org"),

        "maps" => open_url("https://maps.google.com"),

        "netflix" => open_url("https://www.netflix.com"),

        _ => false,
    }
}

// ====================================================
// INTERNET
// ====================================================

fn open_url(url: &str) -> bool {
    if !url.starts_with("https://") {
        return false;
    }

    powershell_script(
        "$ErrorActionPreference = 'Stop'\nStart-Process -FilePath $env:NOVA_URL"
    )
    .env("NOVA_URL", url)
    .status()
    .map(|s| s.success())
    .unwrap_or(false)
}

fn url_encode(text: &str) -> String {
    let mut encoded = String::new();

    for byte in text.bytes() {
        match byte {
            b'a'..=b'z'
            | b'A'..=b'Z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'~' => encoded.push(byte as char),

            b' ' => encoded.push('+'),

            _ => encoded.push_str(&format!("%{:02X}", byte)),
        }
    }

    encoded
}

fn search(query: &str, youtube: bool) {
    let base = if youtube {
        "https://www.youtube.com/results?search_query="
    } else {
        "https://www.google.com/search?q="
    };

    let url = format!("{}{}", base, url_encode(query));

    open_url(&url);
}

// ====================================================
// VOLUME AND MEDIA CONTROL
// ====================================================

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn keybd_event(
        virtual_key: u8,
        scan: u8,
        flags: u32,
        extra: usize,
    );
}

#[cfg(windows)]
fn media_key(key: u8) {
    unsafe {
        keybd_event(key, 0, 0, 0);
        keybd_event(key, 0, 2, 0);
    }
}

#[cfg(not(windows))]
fn media_key(_key: u8) {}

fn volume_up() {
    for _ in 0..5 {
        media_key(0xAF);
    }
}

fn volume_down() {
    for _ in 0..5 {
        media_key(0xAE);
    }
}

// ====================================================
// WORKSPACE PROTECTION
// ====================================================

fn valid_name(name: &str) -> bool {
    let name = name.trim();

    if name.is_empty()
        || name.len() > 120
        || name == "."
        || name == ".."
        || name.ends_with('.')
    {
        return false;
    }

    if name.chars().any(|c| {
        c.is_control() ||
        matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) {
        return false;
    }

    let prefix = name.split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();

    if matches!(
        prefix.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }

    if prefix.len() == 4
        && (prefix.starts_with("COM") || prefix.starts_with("LPT"))
        && prefix.as_bytes()[3].is_ascii_digit()
    {
        return false;
    }

    true
}

#[cfg(windows)]
fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_attributes() & 0x400 != 0)
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

fn safe_existing(nova: &Nova, path: &Path) -> bool {
    if is_link(path) || is_link(&nova.home) {
        return false;
    }

    let Ok(home) = fs::canonicalize(&nova.home) else {
        return false;
    };

    let Ok(target) = fs::canonicalize(path) else {
        return false;
    };

    target.starts_with(home)
}

fn safe_current(nova: &Nova) -> bool {
    nova.current.is_dir()
        && safe_existing(nova, &nova.current)
}

fn find_file(nova: &Nova, name: &str) -> Option<PathBuf> {
    let name = name.trim();

    if !valid_name(name) || !safe_current(nova) {
        return None;
    }

    let exact = nova.current.join(name);

    if exact.is_file() && safe_existing(nova, &exact) {
        return Some(exact);
    }

    let text = nova.current.join(format!("{}.txt", name));

    if text.is_file() && safe_existing(nova, &text) {
        return Some(text);
    }

    None
}

// ====================================================
// FOLDER MANAGEMENT
// ====================================================

fn create_folder(nova: &Nova, name: &str) {
    if !valid_name(name) || !safe_current(nova) {
        respond(nova, "Invalid folder name.");
        return;
    }

    let path = nova.current.join(name.trim());

    if path.exists() {
        respond(nova, "That folder already exists.");
        return;
    }

    match fs::create_dir(path) {
        Ok(_) => respond(nova, "Folder created successfully."),
        Err(e) => println!("Folder creation failed: {}", e),
    }
}

fn enter_folder(nova: &mut Nova, name: &str) {
    if !valid_name(name) || !safe_current(nova) {
        respond(nova, "Invalid folder.");
        return;
    }

    let target = nova.current.join(name.trim());

    if target.is_dir() && safe_existing(nova, &target) {
        nova.current = target;
        nova.selected = None;

        respond(nova, "Folder opened.");
    } else {
        respond(nova, "Folder not found.");
    }
}

fn list_files(nova: &Nova) {
    if !safe_current(nova) {
        respond(nova, "Folder unavailable.");
        return;
    }

    println!("\n{}", nova.current.display());
    println!("-----------------------------------");

    let mut entries: Vec<(bool, String)> = Vec::new();

    if let Ok(items) = fs::read_dir(&nova.current) {
        for item in items.flatten() {
            let path = item.path();

            if is_link(&path) {
                continue;
            }

            entries.push((
                path.is_dir(),
                item.file_name().to_string_lossy().to_string(),
            ));
        }
    }

    // Folders first, then files, each group sorted by name.
    entries.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });

    for (is_dir, name) in &entries {
        println!(
            "[{}] {}",
            if *is_dir { "FOLDER" } else { "FILE" },
            name
        );
    }

    let total = entries.len();

    println!("-----------------------------------");

    respond(nova, &format!("{} items found.", total));
}

// ====================================================
// CREATE, READ AND EDIT FILES
// ====================================================

fn create_file(nova: &mut Nova, name: &str) {
    if !valid_name(name) || !safe_current(nova) {
        respond(nova, "Invalid file name.");
        return;
    }

    let filename = if name.to_lowercase().ends_with(".txt") {
        name.to_string()
    } else {
        format!("{}.txt", name)
    };

    let path = nova.current.join(filename);

    if path.exists() {
        respond(nova, "That file already exists. Use open file to work on it.");
        return;
    }

    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(_) => {
            nova.selected = Some(path);

            respond(
                nova,
                "File created. Say write followed by your text.",
            );
        }

        Err(e) => println!("Creation failed: {}", e),
    }
}

fn append_text(nova: &Nova, text: &str) {
    let Some(path) = &nova.selected else {
        respond(nova, "Please select a file first.");
        return;
    };

    let is_text = path.extension()
        .and_then(|s| s.to_str())
        .map(|e| e.eq_ignore_ascii_case("txt"))
        .unwrap_or(false);

    if !is_text || !safe_existing(nova, path) {
        respond(nova, "Cannot edit this file.");
        return;
    }

    #[cfg(windows)]
    {
        // Avoid writing through pre-existing hard-linked files.
        let check = powershell_script(
            r#"
$item = Get-Item -LiteralPath $env:NOVA_PATH -ErrorAction Stop
if ($item.LinkType) { exit 1 }
exit 0
"#,
        )
        .env("NOVA_PATH", path)
        .status();

        if !matches!(check, Ok(status) if status.success()) {
            respond(nova, "Cannot safely edit this file.");
            return;
        }
    }

    let result = OpenOptions::new()
        .append(true)
        .open(path)
        .and_then(|mut f| writeln!(f, "{}", text));

    match result {
        Ok(_) => respond(nova, "Text saved."),
        Err(e) => println!("Cannot write: {}", e),
    }
}

fn read_file(nova: &Nova, name: &str) {
    let Some(path) = find_file(nova, name) else {
        respond(nova, "File not found.");
        return;
    };

    if fs::metadata(&path)
        .map(|m| m.len() > 1_000_000)
        .unwrap_or(true)
    {
        respond(nova, "File is too large to read aloud.");
        return;
    }

    match fs::read_to_string(&path) {
        Ok(text) => {
            println!("\n---------------------------");
            println!("{}", text);
            println!("---------------------------");

            if nova.speak_enabled {
                let preview: String =
                    text.chars().take(1000).collect();

                talk(&preview);
            }
        }

        Err(e) => println!("Read failed: {}", e),
    }
}

// ====================================================
// COPY, MOVE, PASTE AND RENAME
// ====================================================

fn set_clipboard(nova: &mut Nova, name: &str, moving: bool) {
    let Some(path) = find_file(nova, name) else {
        respond(nova, "File not found.");
        return;
    };

    nova.clipboard = Some((path, moving));

    respond(
        nova,
        if moving {
            "Select a destination folder and say paste."
        } else {
            "File copied to Nova clipboard."
        },
    );
}

fn transfer(source: &Path, target: &Path, moving: bool) -> bool {
    let script = if moving {
        r#"
        $ErrorActionPreference = 'Stop'
        [System.IO.File]::Move(
            $env:NOVA_SOURCE,
            $env:NOVA_TARGET
        )
        "#
    } else {
        r#"
        $ErrorActionPreference = 'Stop'
        [System.IO.File]::Copy(
            $env:NOVA_SOURCE,
            $env:NOVA_TARGET,
            $false
        )
        "#
    };

    powershell_script(script)
        .env("NOVA_SOURCE", source)
        .env("NOVA_TARGET", target)
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn paste(nova: &mut Nova) {
    let Some((source, moving)) = nova.clipboard.clone() else {
        respond(nova, "Clipboard empty.");
        return;
    };

    if !safe_existing(nova, &source)
        || !source.is_file()
        || !safe_current(nova)
    {
        respond(nova, "Source file unavailable.");
        return;
    }

    let Some(name) = source.file_name() else {
        return;
    };

    let target = nova.current.join(name);

    if target.exists() || is_link(&target) {
        respond(nova, "A file with that name already exists.");
        return;
    }

    if transfer(&source, &target, moving) {
        if moving {
            nova.clipboard = None;

            if nova.selected.as_ref() == Some(&source) {
                nova.selected = Some(target);
            }

            respond(nova, "File moved successfully.");
        } else {
            respond(nova, "File copied successfully.");
        }
    } else {
        respond(nova, "File transfer failed.");
    }
}

fn rename_file(nova: &mut Nova, text: &str) {
    let Some((old, new)) = text.split_once(" to ") else {
        respond(nova, "Say rename file old name to new name.");
        return;
    };

    let Some(source) = find_file(nova, old) else {
        respond(nova, "File not found.");
        return;
    };

    if !valid_name(new) || !safe_current(nova) {
        respond(nova, "Invalid file name.");
        return;
    }

    let mut target = nova.current.join(new.trim());

    if let Some(extension) = source.extension() {
        target.set_extension(extension);
    }

    if target.exists() || is_link(&target) {
        respond(nova, "That name already exists.");
        return;
    }

    if transfer(&source, &target, true) {
        if nova.selected.as_ref() == Some(&source) {
            nova.selected = Some(target.clone());
        }

        if let Some((path, _)) = &mut nova.clipboard {
            if *path == source {
                *path = target;
            }
        }

        respond(nova, "File renamed.");
    } else {
        respond(nova, "Rename failed.");
    }
}

// ====================================================
// RECYCLE FILES WITH CONFIRMATION
// ====================================================

fn delete_file(nova: &mut Nova, name: &str) {
    let Some(path) = find_file(nova, name) else {
        respond(nova, "File not found.");
        return;
    };

    println!("\nFile: {}", path.display());

    if !confirm("Send this file to the Windows Recycle Bin?") {
        respond(nova, "Cancelled.");
        return;
    }

    if !safe_existing(nova, &path) || !path.is_file() {
        respond(nova, "File no longer available.");
        return;
    }

    let script = r#"
$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName Microsoft.VisualBasic

[Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile(
    $env:NOVA_FILE,
    [Microsoft.VisualBasic.FileIO.UIOption]::DoNothing,
    [Microsoft.VisualBasic.FileIO.RecycleOption]::SendToRecycleBin,
    [Microsoft.VisualBasic.FileIO.UICancelOption]::ThrowException
)
"#;

    let result = powershell_script(script)
        .env("NOVA_FILE", &path)
        .status();

    if matches!(result, Ok(status) if status.success()) {
        if nova.selected.as_ref() == Some(&path) {
            nova.selected = None;
        }

        if nova.clipboard.as_ref()
            .map(|(p, _)| p == &path)
            .unwrap_or(false)
        {
            nova.clipboard = None;
        }

        respond(nova, "File operation completed.");
    } else {
        respond(nova, "Deletion was cancelled or failed.");
    }
}

// ====================================================
// COMPUTER INFORMATION
// ====================================================

fn system_info() {
    let script = r#"
$c = Get-CimInstance Win32_ComputerSystem
$p = Get-CimInstance Win32_Processor
$o = Get-CimInstance Win32_OperatingSystem

$total = [math]::Round($c.TotalPhysicalMemory / 1GB,1)
$free = [math]::Round($o.FreePhysicalMemory / 1024)
$used = [math]::Round(
    (1 - $o.FreePhysicalMemory / $o.TotalVisibleMemorySize) * 100
)

Write-Output "Computer: $($c.Model)"
Write-Output "CPU: $($p.Name)"
Write-Output "CPU usage: $($p.LoadPercentage)%"
Write-Output "RAM: $total GB"
Write-Output "Available RAM: $free MB"
Write-Output "RAM usage: $used%"
Write-Output "Windows: $($o.Caption)"

Get-CimInstance Win32_LogicalDisk -Filter "DriveType=3" |
ForEach-Object {
    $space = [math]::Round($_.FreeSpace / 1GB,1)
    Write-Output "$($_.DeviceID) free: $space GB"
}
"#;

    println!("\n{}", ps_output(script));
}

fn show_battery(nova: &Nova) {
    let value = ps_output(
        r#"
        $b = Get-CimInstance Win32_Battery |
            Select-Object -First 1

        if ($b) {
            "Battery is $($b.EstimatedChargeRemaining) percent"
        } else {
            "Battery information unavailable"
        }
        "#
    );

    respond(nova, &value);
}

// ====================================================
// CONSOLE
// ====================================================

fn clear_screen() {
    let cleared = Command::new(system_program("cmd.exe"))
        .args(["/C", "cls"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);

    if !cleared {
        print!("\x1B[2J\x1B[1;1H");
        let _ = io::stdout().flush();
    }
}

// ====================================================
// COMMAND LIST
// ====================================================

fn help() {
    println!(
        r#"
================================================
              NOVA COMMAND CENTER
================================================

APPLICATIONS
  open chrome
  open edge
  open firefox
  open calculator
  open notepad
  open paint
  open explorer
  open task manager
  open vs code
  open settings
  open control panel
  open device manager
  open command prompt
  open system information
  open sound settings
  open display settings
  open bluetooth settings
  open wifi settings
  open startup apps
  open downloads
  open desktop
  open documents
  open pictures
  open recycle bin
  open this pc
  open music player
  open vlc
  open spotify

INTERNET
  open google
  open youtube
  open github
  open gmail
  open facebook
  open chatgpt
  open whatsapp
  open maps
  search google for [words]
  search youtube for [words]

FILE MANAGEMENT
  create file [name]
  select file [name]
  open file [name]
  read file [name]
  write [text]
  copy file [name]
  cut file [name]
  move file [name]
  paste
  rename file [old] to [new]
  delete file [name]

FOLDER MANAGEMENT
  create folder [name]
  open folder [name]
  show folder
  list files
  go back
  home folder
  where am i

MEDIA
  volume up
  volume down
  mute volume
  play music
  pause music
  next song
  previous song

SYSTEM
  system information
  battery status
  what time is it
  what is the date
  lock computer

ASSISTANT
  hello
  help
  voice mode
  keyboard mode
  mute assistant
  unmute assistant
  clear screen
  exit

TIPS
  Speak or type naturally: "Hey Nova, open the folder notes".
  Run NOVA.exe --check to test microphone, speech and voice support.
  Run NOVA.exe --help to print this list without starting NOVA.

================================================
"#
    );
}

// ====================================================
// DIAGNOSTICS
// ====================================================

/// Starts the speech worker on a background thread so a stuck audio driver can
/// never hang `NOVA.exe --check`.
fn probe_listener() -> Option<Result<(), String>> {
    let (sender, receiver) = std::sync::mpsc::channel();

    std::thread::spawn(move || {
        let result = Listener::new().map(|listener| drop(listener));

        let _ = sender.send(result);
    });

    receiver
        .recv_timeout(std::time::Duration::from_secs(20))
        .ok()
}

fn diagnose() {
    println!("NOVA {} diagnostics", env!("CARGO_PKG_VERSION"));
    println!();

    println!("Windows:      {}", cfg!(windows));
    println!(
        "PowerShell:   {}",
        ps_output("$PSVersionTable.PSVersion.ToString()")
    );

    println!();
    println!("Speech recognition engines:");

    println!(
        "{}",
        ps_output(
            r#"Add-Type -AssemblyName System.Speech
$engines = [System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers()
if ($engines.Count -eq 0) { "  none installed" }
$engines | ForEach-Object { "  " + $_.Culture.Name + " - " + $_.Name }"#
        )
    );

    println!();
    println!("Text to speech voices:");

    println!(
        "{}",
        ps_output(
            r#"Add-Type -AssemblyName System.Speech
$speaker = New-Object System.Speech.Synthesis.SpeechSynthesizer
$voices = $speaker.GetInstalledVoices()
if ($voices.Count -eq 0) { "  none installed" }
$voices | ForEach-Object { "  " + $_.VoiceInfo.Name }
$speaker.Dispose()"#
        )
    );

    println!();
    println!("Microphone:");

    println!(
        "{}",
        ps_output(
            r#"Add-Type -AssemblyName System.Speech
try {
    $engine = New-Object System.Speech.Recognition.SpeechRecognitionEngine
    $engine.SetInputToDefaultAudioDevice()
    "  default input device is available"
    $engine.Dispose()
} catch {
    "  " + $_.Exception.Message
}"#
        )
    );

    println!();
    println!("Voice engine:");

    match probe_listener() {
        Some(Ok(())) => {
            println!("  speech worker answered; voice mode is available");
        }

        Some(Err(reason)) => {
            println!("  voice mode unavailable: {}", reason);
        }

        None => {
            println!("  speech worker did not answer within 20 seconds");
        }
    }

    println!();
    println!(
        "Default mode: {}",
        if cfg!(windows) {
            "voice input via Windows Speech Recognition"
        } else {
            "keyboard only (NOVA needs Windows for voice and system control)"
        }
    );
}

// ====================================================
// COMMAND EXECUTION
// ====================================================

/// Returns the text that follows the word "write" in the spoken command,
/// taken from the original (case preserved) input.
fn write_payload<'a>(original: &'a str, normalized: &str) -> Option<&'a str> {
    if normalized != "write" && !normalized.starts_with("write ") {
        return None;
    }

    let lowered = original.to_ascii_lowercase();

    let mut offset = 0;

    while let Some(found) = lowered[offset..].find("write") {
        let start = offset + found;
        let end = start + "write".len();

        let begins_word = start == 0
            || !lowered.as_bytes()[start - 1].is_ascii_alphanumeric();

        let ends_word = match lowered[end..].chars().next() {
            None => true,
            Some(character) => character.is_whitespace(),
        };

        if begins_word && ends_word {
            return Some(original[end..].trim());
        }

        offset = end;
    }

    None
}

fn execute(nova: &mut Nova, original: &str) -> bool {
    let original = original.trim();

    if original.is_empty() {
        return true;
    }

    // Normalisation expands spoken aliases ("turn it up", "show me my
    // files", polite prefixes, ...) into the canonical command names.
    let normalized = commands::normalize(original);

    if normalized.is_empty() {
        return true;
    }

    let cmd = normalized.as_str();

    if let Some(text) = write_payload(original, cmd) {
        append_text(nova, text);
        return true;
    }

    if let Some(name) = cmd.strip_prefix("create folder ") {
        create_folder(nova, name);

    } else if let Some(name) = cmd.strip_prefix("open folder ") {
        enter_folder(nova, name);

    } else if let Some(name) = cmd.strip_prefix("create file ") {
        create_file(nova, name);

    } else if let Some(name) = cmd.strip_prefix("select file ") {
        if let Some(path) = find_file(nova, name) {
            nova.selected = Some(path);
            respond(nova, "File selected.");
        } else {
            respond(nova, "File not found.");
        }

    } else if let Some(name) = cmd.strip_prefix("open file ") {
        if let Some(path) = find_file(nova, name) {
            let result = Command::new(system_program("notepad.exe"))
                .arg(&path)
                .spawn();

            if result.is_ok() {
                nova.selected = Some(path);
                respond(nova, "Opening in Notepad.");
            }
        } else {
            respond(nova, "File not found.");
        }

    } else if let Some(name) = cmd.strip_prefix("read file ") {
        read_file(nova, name);

    } else if let Some(name) = cmd.strip_prefix("copy file ") {
        set_clipboard(nova, name, false);

    } else if let Some(name) = cmd.strip_prefix("cut file ") {
        set_clipboard(nova, name, true);

    } else if let Some(name) = cmd.strip_prefix("move file ") {
        set_clipboard(nova, name, true);

    } else if let Some(name) = cmd.strip_prefix("rename file ") {
        rename_file(nova, name);

    } else if let Some(name) = cmd.strip_prefix("delete file ") {
        delete_file(nova, name);

    } else if let Some(query) = cmd.strip_prefix("search youtube for ") {
        search(query, true);

    } else if let Some(query) = cmd.strip_prefix("search google for ") {
        search(query, false);

    } else if let Some(query) = cmd.strip_prefix("search for ") {
        search(query, false);

    } else if let Some(name) = cmd.strip_prefix("open ") {
        if open_application(name) {
            respond(nova, &format!("Opening {}.", name));
        } else {
            respond(nova, "Application not installed or configured.");
        }

    } else {
        match cmd {
            "hello" | "hello nova" | "hi" => {
                respond(nova, &greeting());
            }

            "help" | "show commands" => help(),

            "paste" | "paste file" => paste(nova),

            "list files" | "show files" => list_files(nova),

            "show folder" => {
                if safe_current(nova) {
                    let _ = Command::new(
                        windows_dir().join("explorer.exe")
                    )
                    .arg(&nova.current)
                    .spawn();
                }
            }

            "where am i" | "current folder" => {
                println!("Location: {}", nova.current.display());
            }

            "back" | "go back" => {
                if nova.current != nova.home {
                    nova.current.pop();
                    nova.selected = None;

                    respond(nova, "Previous folder opened.");
                } else {
                    respond(nova, "Already in the home folder.");
                }
            }

            "home folder" => {
                nova.current = nova.home.clone();
                nova.selected = None;

                respond(nova, "Home folder opened.");
            }

            "volume up" | "increase volume" => {
                volume_up();
                println!("Volume increased.");
            }

            "volume down" | "decrease volume" => {
                volume_down();
                println!("Volume decreased.");
            }

            "mute volume" | "unmute volume" | "toggle mute" => {
                media_key(0xAD);
                println!("System mute toggled.");
            }

            "play music" | "pause music" | "play pause" => {
                media_key(0xB3);
                println!("Play/pause toggled.");
            }

            "next song" | "next track" => {
                media_key(0xB0);
            }

            "previous song" | "previous track" => {
                media_key(0xB1);
            }

            "battery" | "battery status" => show_battery(nova),

            "time" | "what time is it" => {
                let time = ps_output("Get-Date -Format 'h:mm tt'");

                respond(nova, &format!("The time is {}", time));
            }

            "date" | "what is the date" => {
                let date = ps_output(
                    "Get-Date -Format 'dddd, MMMM d, yyyy'"
                );

                respond(nova, &format!("Today is {}", date));
            }

            "system information" | "computer information" => {
                system_info();
            }

            "lock computer" | "lock pc" => {
                if confirm("Lock this computer?") {
                    start_program(
                        &system_program("rundll32.exe"),
                        &["user32.dll,LockWorkStation"],
                    );
                }
            }

            "voice mode" | "start listening" => {
                nova.voice_mode = true;
                respond(nova, "Voice control enabled.");
            }

            "keyboard mode" | "stop listening" => {
                nova.voice_mode = false;
                respond(nova, "Keyboard control enabled.");
            }

            "mute assistant" => {
                nova.speak_enabled = false;
                println!("Assistant voice disabled.");
            }

            "unmute assistant" => {
                nova.speak_enabled = true;
                respond(nova, "Voice enabled.");
            }

            "clear screen" | "clear" => {
                clear_screen();
            }

            "goodbye" | "exit" | "close nova" => {
                respond(nova, &format!("Goodbye {}.", user_name()));
                return false;
            }

            _ => {
                println!("Unknown command: {}", original);
                println!("Enter HELP for available commands.");
            }
        }
    }

    true
}

// ====================================================
// STARTUP
// ====================================================

fn main() {
    match env::args().nth(1).as_deref() {
        Some("--version") | Some("-V") => {
            println!("NOVA {}", env!("CARGO_PKG_VERSION"));
            return;
        }

        Some("--help") | Some("-h") => {
            help();
            return;
        }

        Some("--check") | Some("-c") => {
            diagnose();
            return;
        }

        _ => {}
    }

    if !cfg!(windows) {
        println!("NOVA requires Windows 10 or 11.");
        println!("Run NOVA.exe --check on Windows to test the voice engine.");
        return;
    }

    let profile = match env::var_os("USERPROFILE") {
        Some(path) => PathBuf::from(path),

        None => {
            println!("Windows profile unavailable.");
            return;
        }
    };

    let home = profile.join("NOVA Files");

    if is_link(&home) {
        println!("Invalid working folder.");
        return;
    }

    if let Err(e) = fs::create_dir_all(&home) {
        println!("Cannot create workspace: {}", e);
        return;
    }

    let mut nova = Nova {
        home: home.clone(),
        current: home,
        selected: None,
        clipboard: None,
        voice_mode: false,
        speak_enabled: true,
    };

    let mut listener: Option<Engine> = None;

    println!(
        r#"
=======================================================

        NN   N    OOO    V     V    AAA
        N N  N   O   O   V     V   A   A
        N  N N   O   O    V   V    AAAAA
        N   NN   O   O     V V     A   A
        N    N    OOO       V      A   A

              DESKTOP VOICE ASSISTANT
                  VERSION {}

=======================================================

               Developed for SIAM
               Powered by Rust

=======================================================
"#,
        env!("CARGO_PKG_VERSION")
    );

    println!("Workspace: {}", nova.home.display());

    println!();
    println!("[1] Voice control");
    println!("[2] Keyboard control");
    println!("[3] Show commands");
    println!("[0] Exit");

    let mode = input("\nChoose mode: ").unwrap_or_default();

    match mode.trim().to_lowercase().as_str() {
        "1" | "voice" => nova.voice_mode = true,
        "3" | "help" => help(),
        "0" | "exit" | "quit" => return,
        _ => {}
    }

    respond(&nova, &format!("Hello {}. Nova is ready.", user_name()));

    let mut missed = 0;

    loop {
        let command = if nova.voice_mode {
            if listener.is_none() {
                println!("\nInitializing speech engine...");

                match Engine::new() {
                    Ok(engine) => {
                        listener = Some(engine);
                        println!("Speech engine ready.");
                    }

                    Err(error) => {
                        println!("{}", error);
                        println!("Switching to keyboard mode.");

                        nova.voice_mode = false;
                        continue;
                    }
                }
            }

            println!("\n[LISTENING] Say a command...");

            let result = listener.as_mut()
                .unwrap()
                .listen();

            match result {
                Ok(Some(text)) => {
                    missed = 0;
                    println!("YOU > {}", text);
                    text
                }

                Ok(None) => {
                    missed += 1;

                    println!("No clear speech detected.");

                    if missed >= 3 {
                        println!("Switching to keyboard mode.");

                        nova.voice_mode = false;
                        listener = None;
                        missed = 0;
                    }

                    continue;
                }

                Err(error) => {
                    println!("Speech error: {}", error);

                    listener = None;
                    nova.voice_mode = false;
                    continue;
                }
            }
        } else {
            listener = None;

            match input("\nYOU > ") {
                Some(text) => text,
                None => break,
            }
        };

        if !execute(&mut nova, &command) {
            break;
        }

        if !nova.voice_mode {
            listener = None;
        }
    }

    println!("NOVA stopped.");
}

#[cfg(test)]
mod tests {
    use super::{base64_encode, encode_script, write_payload};

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn encoded_script_is_utf16le_base64() {
        // "Hi" -> 48 00 69 00 -> "SABpAA=="
        assert_eq!(encode_script("Hi"), "SABpAA==");
    }

    #[test]
    fn write_payload_keeps_original_case() {
        assert_eq!(
            write_payload("Write Hello World", "write hello world"),
            Some("Hello World")
        );

        assert_eq!(write_payload("please write ok", "write ok"), Some("ok"));
        assert_eq!(write_payload("open notepad", "open notepad"), None);
        assert_eq!(write_payload("overwrite me", "overwrite me"), None);
    }
}
