pub fn normalize(input: &str) -> String {
    let mut text = input
        .trim()
        .to_lowercase()
        .replace('’', "'")
        .replace(',', " ")
        .replace('?', " ")
        .replace('!', " ");

    text = text
        .trim_end_matches('.')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    let prefixes = [
        "hey nova ",
        "hello nova ",
        "okay nova ",
        "ok nova ",
        "nova ",
        "could you please ",
        "can you please ",
        "would you please ",
        "could you ",
        "can you ",
        "would you ",
        "please ",
        "i want you to ",
        "i need you to ",
        "will you ",
        "just ",
    ];

    for _ in 0..5 {
        let mut changed = false;

        for prefix in prefixes {
            if let Some(rest) = text.strip_prefix(prefix) {
                text = rest.trim().to_string();
                changed = true;
                break;
            }
        }

        if !changed {
            break;
        }
    }

    for ending in [
        " please",
        " for me",
        " right now",
        " now",
    ] {
        if let Some(rest) = text.strip_suffix(ending) {
            text = rest.to_string();
        }
    }

    let aliases = [
        ("turn up the volume", "volume up"),
        ("turn down the volume", "volume down"),
        ("turn the volume up", "volume up"),
        ("turn the volume down", "volume down"),
        ("increase the volume", "volume up"),
        ("decrease the volume", "volume down"),
        ("make it louder", "volume up"),
        ("make it quieter", "volume down"),
        ("make the sound louder", "volume up"),
        ("make the sound lower", "volume down"),
        ("mute the sound", "mute volume"),
        ("mute the volume", "mute volume"),
        ("mute my computer", "mute volume"),

        ("play the music", "play music"),
        ("pause the music", "pause music"),
        ("stop the music", "pause music"),
        ("resume music", "play music"),
        ("skip this song", "next song"),
        ("skip song", "next song"),
        ("play next song", "next song"),
        ("play previous song", "previous song"),

        ("what's the time", "time"),
        ("what is the time", "time"),
        ("tell me the time", "time"),
        ("tell me the current time", "time"),
        ("current time", "time"),

        ("what day is it", "date"),
        ("what's the date", "date"),
        ("today's date", "date"),
        ("tell me today's date", "date"),

        ("what's my battery percentage", "battery status"),
        ("what is my battery percentage", "battery status"),
        ("check battery", "battery status"),
        ("check my battery", "battery status"),
        ("battery percentage", "battery status"),
        ("how much battery is left", "battery status"),

        ("show me my files", "list files"),
        ("show my files", "list files"),
        ("show all files", "list files"),
        ("show me the files", "list files"),
        ("show this folder", "show folder"),
        ("open current folder", "show folder"),

        ("take me back", "go back"),
        ("previous folder", "go back"),
        ("go to the previous folder", "go back"),
        ("go home", "home folder"),

        ("paste it", "paste"),
        ("paste here", "paste"),
        ("paste the file", "paste"),

        ("open my browser", "open chrome"),
        ("open browser", "open chrome"),
        ("open the browser", "open chrome"),
        ("i want to watch youtube", "open youtube"),
        ("open my downloads", "open downloads"),
        ("open my documents", "open documents"),
        ("open my computer", "open this pc"),

        ("show computer information", "system information"),
        ("show system information", "system information"),
        ("show my computer details", "system information"),

        ("lock my computer", "lock computer"),
        ("lock my laptop", "lock computer"),

        ("what can you do", "help"),
        ("show your commands", "help"),
        ("show all commands", "help"),

        ("stop listening", "keyboard mode"),
        ("switch to typing", "keyboard mode"),
        ("switch to keyboard", "keyboard mode"),

        ("good bye", "exit"),
        ("bye nova", "exit"),
        ("quit nova", "exit"),
    ];

    for (from, to) in aliases {
        if text == from {
            return to.to_string();
        }
    }

    let patterns = [
        ("create a new folder called ", "create folder "),
        ("create a new folder named ", "create folder "),
        ("create a folder called ", "create folder "),
        ("create a folder named ", "create folder "),
        ("make a new folder called ", "create folder "),
        ("make a folder called ", "create folder "),
        ("make a folder named ", "create folder "),
        ("create a folder ", "create folder "),
        ("make a folder ", "create folder "),

        ("create a new file called ", "create file "),
        ("create a file named ", "create file "),
        ("create a file called ", "create file "),
        ("create a document named ", "create file "),
        ("create a document called ", "create file "),
        ("make a file called ", "create file "),
        ("make a file ", "create file "),

        ("open the folder ", "open folder "),
        ("go to folder ", "open folder "),
        ("enter folder ", "open folder "),

        ("open the file ", "open file "),
        ("read the file ", "read file "),
        ("read out file ", "read file "),

        ("copy the file ", "copy file "),
        ("cut the file ", "cut file "),
        ("move the file ", "move file "),
        ("rename the file ", "rename file "),
        ("delete the file ", "delete file "),

        ("search on youtube for ", "search youtube for "),
        ("look on youtube for ", "search youtube for "),
        ("find a video about ", "search youtube for "),

        ("search on google for ", "search google for "),
        ("google search for ", "search google for "),
        ("look up ", "search google for "),
        ("find information about ", "search google for "),

        ("launch the ", "open "),
        ("launch ", "open "),
        ("start the ", "open "),
        ("start ", "open "),
        ("open up ", "open "),
        ("open the ", "open "),
        ("bring up ", "open "),
        ("run the application ", "open "),
    ];

    for (from, to) in patterns {
        if let Some(rest) = text.strip_prefix(from) {
            text = format!("{}{}", to, rest.trim());
            break;
        }
    }

    let applications = [
        ("open you tube", "open youtube"),
        ("open google chrome", "open chrome"),
        ("open chrome browser", "open chrome"),
        ("open google browser", "open chrome"),
        ("open note pad", "open notepad"),
        ("open the calculator", "open calculator"),
        ("open calculator app", "open calculator"),
        ("open windows explorer", "open explorer"),
        ("open my files", "open explorer"),
        ("open windows settings", "open settings"),
        ("open visual studio code", "open vs code"),
        ("open vsco", "open vs code"),
        ("open v s code", "open vs code"),
        ("open git hub", "open github"),
        ("open chat gpt", "open chatgpt"),
        ("open chat g p t", "open chatgpt"),
        ("open face book", "open facebook"),
        ("open whats app", "open whatsapp"),
    ];

    for (from, to) in applications {
        if text == from {
            return to.to_string();
        }
    }

    text
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn strips_wake_word_and_politeness() {
        assert_eq!(
            normalize("Hey Nova, what time is it?"),
            "what time is it"
        );

        assert_eq!(
            normalize("Could you please open the folder Documents"),
            "open folder documents"
        );
    }

    #[test]
    fn expands_spoken_aliases() {
        assert_eq!(normalize("Turn up the volume"), "volume up");
        assert_eq!(normalize("make it louder"), "volume up");
        assert_eq!(normalize("What's the time"), "time");
        assert_eq!(normalize("lock my laptop"), "lock computer");
        assert_eq!(normalize("show me my files"), "list files");
    }

    #[test]
    fn rewrites_file_phrases() {
        assert_eq!(
            normalize("create a new folder called Projects"),
            "create folder projects"
        );

        assert_eq!(normalize("read out file notes"), "read file notes");

        assert_eq!(
            normalize("search on youtube for lo-fi beats"),
            "search youtube for lo-fi beats"
        );
    }

    #[test]
    fn keeps_plain_commands() {
        assert_eq!(normalize("list files"), "list files");
        assert_eq!(normalize("open notepad"), "open notepad");
        assert_eq!(normalize("create file report"), "create file report");
    }
}
