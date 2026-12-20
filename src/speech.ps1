$ErrorActionPreference = "Stop"

try {
    [Console]::OutputEncoding =
        New-Object System.Text.UTF8Encoding($false)

    [Console]::InputEncoding =
        New-Object System.Text.UTF8Encoding($false)

    Add-Type -AssemblyName System.Speech

    $recognizerInfo =
        [System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers() |
        Where-Object {
            $_.Culture.Name -like "en-*"
        } |
        Select-Object -First 1

    if ($null -eq $recognizerInfo) {
        throw "English Windows speech recognition is not installed."
    }

    $recognizer =
        [System.Speech.Recognition.SpeechRecognitionEngine]::new(
            $recognizerInfo
        )

    $recognizer.SetInputToDefaultAudioDevice()

    $grammar =
        New-Object System.Speech.Recognition.DictationGrammar

    $recognizer.LoadGrammar($grammar)

    [Console]::WriteLine("READY")
    [Console]::Out.Flush()

    while ($true) {

        $command = [Console]::ReadLine()

        if ($null -eq $command -or $command -eq "QUIT") {
            break
        }

        if ($command -eq "LISTEN") {

            $result = $recognizer.Recognize(
                [TimeSpan]::FromSeconds(10)
            )

            if ($null -eq $result) {
                [Console]::WriteLine("NONE")
            }
            elseif ($result.Confidence -lt 0.65) {
                [Console]::WriteLine("UNCLEAR")
            }
            else {
                $text = $result.Text -replace "[\r\n]", " "
                [Console]::WriteLine("TEXT:" + $text)
            }

            [Console]::Out.Flush()
        }
    }

    $recognizer.Dispose()
}
catch {
    $message = $_.Exception.Message -replace "[\r\n]", " "

    [Console]::WriteLine("ERROR:" + $message)
    [Console]::Out.Flush()
}
