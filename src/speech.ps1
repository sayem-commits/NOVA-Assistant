$ErrorActionPreference = "Stop"

$recognizer = $null

try {

    [Console]::OutputEncoding =
        New-Object System.Text.UTF8Encoding($false)

    [Console]::InputEncoding =
        New-Object System.Text.UTF8Encoding($false)

    Add-Type -AssemblyName System.Speech

    $installedRecognizers =
        [System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers()

    $englishRecognizer = $installedRecognizers |
        Where-Object {
            $_.Culture.Name -like "en-*"
        } |
        Select-Object -First 1

    if ($null -eq $englishRecognizer) {
        throw "English speech recognition engine is not installed."
    }

    $recognizer = [System.Speech.Recognition.SpeechRecognitionEngine]::new(
        $englishRecognizer
    )

    $recognizer.SetInputToDefaultAudioDevice()

    $dictationGrammar =
        New-Object System.Speech.Recognition.DictationGrammar

    $recognizer.LoadGrammar($dictationGrammar)

    $recognizer.InitialSilenceTimeout =
        [TimeSpan]::FromSeconds(8)

    $recognizer.EndSilenceTimeout =
        [TimeSpan]::FromMilliseconds(700)

    [Console]::WriteLine("READY")

    [Console]::Out.Flush()

    while ($true) {

        $request = [Console]::ReadLine()

        if ($null -eq $request) {
            break
        }

        if ($request -eq "QUIT") {
            break
        }

        if ($request -ne "LISTEN") {
            continue
        }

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

            $recognizedText = $result.Text.Trim()

            $recognizedText =
                $recognizedText -replace "[\r\n]", " "

            [Console]::WriteLine(
                "TEXT:" + $recognizedText
            )
        }

        [Console]::Out.Flush()
    }

}
catch {

    $errorMessage = $_.Exception.Message

    $errorMessage =
        $errorMessage -replace "[\r\n]", " "

    [Console]::WriteLine(
        "ERROR:" + $errorMessage
    )

    [Console]::Out.Flush()

}
finally {

    if ($null -ne $recognizer) {
        $recognizer.Dispose()
    }

}
