use cpal::traits::{
    DeviceTrait,
    HostTrait,
    StreamTrait,
};

use cpal::{
    Device,
    SampleFormat,
    Stream,
    StreamConfig,
};

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub struct Listener {
    device: Device,
    config: StreamConfig,
    format: SampleFormat,
    whisper: PathBuf,
    model: PathBuf,
}

impl Listener {
    pub fn new() -> Result<Self, String> {
        let host = cpal::default_host();

        let device = host
            .default_input_device()
            .ok_or("No microphone detected.")?;

        let supported = device
            .default_input_config()
            .map_err(|e| e.to_string())?;

        let format = supported.sample_format();

        let config: StreamConfig = supported.into();

        let folder = env::current_exe()
            .map_err(|e| e.to_string())?
            .parent()
            .ok_or("Application folder unavailable")?
            .to_path_buf();

        let whisper = folder.join("whisper-cli.exe");
        let model = folder.join("ggml-base.en.bin");

        if !whisper.is_file() {
            return Err(
                "Missing whisper-cli.exe. Extract the complete ZIP file."
                    .into(),
            );
        }

        if !model.is_file() {
            return Err(
                "Missing Whisper AI model: ggml-base.en.bin"
                    .into(),
            );
        }

        println!();
        println!("======================================");
        println!("       NOVA AI VOICE ENGINE");
        println!("======================================");

        println!(
            "Microphone: {}",
            device.name().unwrap_or_default()
        );

        println!(
            "Sample rate: {} Hz",
            config.sample_rate.0
        );

        println!(
            "Channels: {}",
            config.channels
        );

        println!("Recognition: Whisper AI");
        println!("Language: English");
        println!("Processing: Offline");
        println!("======================================");

        Ok(Self {
            device,
            config,
            format,
            whisper,
            model,
        })
    }

    fn make_stream(
        &self,
        samples: Arc<Mutex<Vec<f32>>>,
        error: Arc<Mutex<Option<String>>>,
    ) -> Result<Stream, String> {
        let channels = self.config.channels as usize;

        let on_error = move |err: cpal::StreamError| {
            if let Ok(mut value) = error.lock() {
                *value = Some(err.to_string());
            }
        };

        let result = match self.format {
            SampleFormat::F32 => {
                self.device.build_input_stream(
                    &self.config,
                    move |data: &[f32], _| {
                        if let Ok(mut output) = samples.lock() {
                            for frame in data.chunks_exact(channels) {
                                let value =
                                    frame.iter().sum::<f32>()
                                    / channels as f32;

                                output.push(value);
                            }
                        }
                    },
                    on_error,
                    None,
                )
            }

            SampleFormat::I16 => {
                self.device.build_input_stream(
                    &self.config,
                    move |data: &[i16], _| {
                        if let Ok(mut output) = samples.lock() {
                            for frame in data.chunks_exact(channels) {
                                let value = frame
                                    .iter()
                                    .map(|v| *v as f32 / 32768.0)
                                    .sum::<f32>()
                                    / channels as f32;

                                output.push(value);
                            }
                        }
                    },
                    on_error,
                    None,
                )
            }

            SampleFormat::U16 => {
                self.device.build_input_stream(
                    &self.config,
                    move |data: &[u16], _| {
                        if let Ok(mut output) = samples.lock() {
                            for frame in data.chunks_exact(channels) {
                                let value = frame
                                    .iter()
                                    .map(|v| {
                                        (*v as f32 - 32768.0)
                                            / 32768.0
                                    })
                                    .sum::<f32>()
                                    / channels as f32;

                                output.push(value);
                            }
                        }
                    },
                    on_error,
                    None,
                )
            }

            _ => {
                return Err(
                    "Unsupported microphone sample format.".into(),
                );
            }
        };

        result.map_err(|e| e.to_string())
    }

    fn record(&self) -> Result<Option<Vec<f32>>, String> {
        let samples = Arc::new(Mutex::new(Vec::<f32>::new()));

        let error = Arc::new(Mutex::new(None));

        let stream = self.make_stream(
            samples.clone(),
            error.clone(),
        )?;

        stream.play().map_err(|e| e.to_string())?;

        let started = Instant::now();

        let mut last_voice = Instant::now();

        let mut speech_started = false;

        let mut speech_frames = 0u32;

        let mut previous_length = 0usize;

        let mut noise_sum = 0.0f32;
        let mut noise_frames = 0u32;

        println!();
        println!("Calibrating microphone...");
        println!("Remain quiet for half a second.");

        loop {
            thread::sleep(Duration::from_millis(80));

            if let Ok(mut status) = error.lock() {
                if let Some(message) = status.take() {
                    return Err(message);
                }
            }

            let data = samples.lock()
                .map_err(|_| "Microphone buffer unavailable")?;

            let elapsed = started.elapsed();

            if data.len() <= previous_length {
                drop(data);

                if elapsed > Duration::from_secs(12) {
                    break;
                }

                continue;
            }

            let recent = &data[previous_length..];

            let rms = (
                recent.iter()
                    .map(|v| v * v)
                    .sum::<f32>()
                / recent.len() as f32
            ).sqrt();

            previous_length = data.len();

            drop(data);

            if elapsed < Duration::from_millis(500) {
                noise_sum += rms;
                noise_frames += 1;
                continue;
            }

            let noise_floor = if noise_frames > 0 {
                noise_sum / noise_frames as f32
            } else {
                0.002
            };

            let threshold =
                (noise_floor * 2.7).clamp(0.003, 0.055);

            let bars = ((rms * 250.0) as usize).min(32);

            print!(
                "\rMIC [{}{}] {}           ",
                "#".repeat(bars),
                "-".repeat(32 - bars),
                if speech_started {
                    "Recording"
                } else {
                    "Speak now"
                }
            );

            let _ = io::stdout().flush();

            if rms >= threshold {
                speech_frames += 1;
                last_voice = Instant::now();

                if speech_frames >= 2 {
                    speech_started = true;
                }
            }

            if speech_started
                && last_voice.elapsed()
                    > Duration::from_millis(1250)
            {
                break;
            }

            if !speech_started
                && elapsed > Duration::from_secs(8)
            {
                break;
            }

            if elapsed > Duration::from_secs(15) {
                break;
            }
        }

        drop(stream);

        println!();

        let recorded = samples.lock()
            .map_err(|_| "Unable to read audio")?
            .clone();

        if !speech_started
            || speech_frames < 3
            || recorded.is_empty()
        {
            println!("No clear voice detected.");

            return Ok(None);
        }

        Ok(Some(recorded))
    }

    fn resample(&self, input: &[f32]) -> Vec<f32> {
        let source_rate = self.config.sample_rate.0 as f64;

        let target_rate = 16000.0;

        let ratio = source_rate / target_rate;

        let count =
            (input.len() as f64 / ratio) as usize;

        let mut output = Vec::with_capacity(count);

        for i in 0..count {
            let start = (i as f64 * ratio) as usize;

            let end = (((i + 1) as f64 * ratio) as usize)
                .max(start + 1)
                .min(input.len());

            if start >= input.len() || end <= start {
                break;
            }

            let value =
                input[start..end].iter().sum::<f32>()
                / (end - start) as f32;

            output.push(value);
        }

        output
    }

    fn save_audio(
        &self,
        path: &Path,
        audio: &[f32],
    ) -> Result<(), String> {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };

        let mut writer =
            hound::WavWriter::create(path, spec)
                .map_err(|e| e.to_string())?;

        let peak = audio.iter()
            .fold(0.0f32, |a, b| a.max(b.abs()));

        let gain = if peak > 0.001 {
            (0.85 / peak).min(5.0)
        } else {
            1.0
        };

        for sample in audio {
            let value = (sample * gain)
                .clamp(-1.0, 1.0);

            writer.write_sample(
                (value * 32767.0) as i16
            ).map_err(|e| e.to_string())?;
        }

        writer.finalize().map_err(|e| e.to_string())
    }

    pub fn listen(
        &mut self,
    ) -> Result<Option<String>, String> {
        let Some(recorded) = self.record()? else {
            return Ok(None);
        };

        println!("NOVA is understanding your voice...");

        let temp = tempfile::tempdir()
            .map_err(|e| e.to_string())?;

        let wav = temp.path().join("voice.wav");

        let output = temp.path().join("transcript");

        let transcript =
            temp.path().join("transcript.txt");

        let audio = self.resample(&recorded);

        self.save_audio(&wav, &audio)?;

        let result = Command::new(&self.whisper)
            .arg("-m")
            .arg(&self.model)
            .arg("-f")
            .arg(&wav)
            .arg("-l")
            .arg("en")
            .arg("-t")
            .arg("3")
            .arg("-nt")
            .arg("-otxt")
            .arg("-of")
            .arg(&output)
            .output()
            .map_err(|e| e.to_string())?;

        if !result.status.success() {
            return Err(format!(
                "Whisper failed: {}",
                String::from_utf8_lossy(&result.stderr)
            ));
        }

        let text = fs::read_to_string(&transcript)
            .map_err(|e| {
                format!("Cannot read transcript: {}", e)
            })?;

        let text = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");

        if text.is_empty()
            || text.starts_with('[')
            || text.starts_with('(')
        {
            return Ok(None);
        }

        Ok(Some(text))
    }
}
