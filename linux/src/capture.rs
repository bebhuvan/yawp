//! Microphone capture. The sound server (`PipeWire`) is asked for 16 kHz mono
//! float samples directly, so it does the resampling with its own filters.

use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use cpal::{
    BufferSize, Device, DeviceDirection, ErrorKind, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use yawp_core::SAMPLE_RATE;

use crate::typing;

/// The names of the microphones connected now, as the sound server gives them.
pub fn microphones() -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for microphone in connected() {
        if !names.contains(&microphone.name) {
            names.push(microphone.name);
        }
    }
    names
}

/// A recording device, told apart from everything else the sound server offers.
struct Connected {
    device: Device,
    name: String,
    /// A headset's stand-in; see [`kind`].
    stand_in: bool,
}

fn connected() -> Vec<Connected> {
    let devices = match cpal::default_host().input_devices() {
        Ok(devices) => devices,
        Err(e) => {
            eprintln!("yawp: cannot list microphones: {e}");
            return Vec::new();
        }
    };
    devices
        .filter_map(|device| {
            let about = device.description().ok()?;
            let kind = kind(
                about.direction(),
                about.driver().is_some(),
                device.id().ok()?.id(),
            )?;
            Some(Connected {
                name: about.name().to_owned(),
                stand_in: kind == Kind::StandIn,
                device,
            })
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Driven,
    StandIn,
}

/// Which kind of microphone a sound server node is, or `None` for anything
/// else: a speaker (which can be "recorded" too, and earbuds have the same name
/// as their microphone), another program's recording, or "`default_input`".
///
/// A real recording device only records and has a driver. Bluetooth earbuds that
/// are playing music have no microphone yet, only a stand-in without a driver;
/// recording from it is what makes `WirePlumber` switch them to headset mode.
fn kind(direction: DeviceDirection, driver: bool, node: &str) -> Option<Kind> {
    if direction != DeviceDirection::Input {
        None
    } else if driver {
        Some(Kind::Driven)
    } else if node.starts_with("bluez_input.") {
        Some(Kind::StandIn)
    } else {
        None
    }
}

/// An open microphone. Dropping it closes the device and waits for its thread.
pub struct Microphone {
    /// Taken only when dropping.
    stream: Option<Stream>,
    closing: Arc<AtomicBool>,
    /// The name of the one that was chosen; `None` for the system's default.
    pub name: Option<String>,
}

#[cfg(test)]
impl Microphone {
    /// One that hears nothing, for tests without a device.
    pub fn closed() -> Self {
        Self {
            stream: None,
            closing: Arc::default(),
            name: None,
        }
    }
}

impl fmt::Debug for Microphone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Microphone")
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        // Closing a microphone chosen by name is reported as "Device disconnected",
        // which must not count as a failed recording.
        self.closing.store(true, Ordering::Release);
        drop(self.stream.take());
    }
}

/// `wpctl` answers in milliseconds, or not at all when the sound server hangs.
const ANSWER_WAIT: Duration = Duration::from_secs(2);
const LONGEST_ANSWER: u64 = 64 * 1024;

/// The name of the system's default microphone. The audio library only knows it
/// as "default", so `WirePlumber`'s own tool is asked; `None` without it.
pub fn default_name() -> Option<String> {
    let output = typing::output_with_timeout(
        "wpctl",
        &["inspect", "@DEFAULT_AUDIO_SOURCE@"],
        ANSWER_WAIT,
        LONGEST_ANSWER,
    )
    .ok()?;
    described(&String::from_utf8_lossy(&output))
}

/// The description in what `wpctl inspect` prints.
fn described(inspected: &str) -> Option<String> {
    inspected.lines().find_map(|line| {
        let (key, value) = line.split_once(" = ")?;
        key.trim_start_matches([' ', '*'])
            .eq("node.description")
            .then(|| value.trim().trim_matches('"').to_owned())
    })
}

/// Opens the microphone named `chosen`, or the default one when it is `None`
/// or not connected (earbuds switched off, say: dictation still works). Every
/// piece of audio goes to `sink` on the audio thread as it arrives; an error
/// that ends the recording goes to `fail`.
pub fn start(
    chosen: Option<&str>,
    mut sink: impl FnMut(&[f32]) + Send + 'static,
    mut fail: impl FnMut(String) + Send + 'static,
) -> Result<Microphone, cpal::Error> {
    let closing = Arc::new(AtomicBool::new(false));
    let closed_by_us = Arc::clone(&closing);
    let host = cpal::default_host();
    let named = chosen.and_then(|name| {
        // Earbuds already in headset mode may show both; the stand-in is the
        // one that keeps them there while it is being recorded.
        let found = connected()
            .into_iter()
            .filter(|microphone| microphone.name == name)
            .max_by_key(|microphone| microphone.stand_in);
        if found.is_none() {
            eprintln!("yawp: microphone '{name}' is not connected; using the default");
        }
        found
    });
    let (named, name) = named
        .map(|microphone| (microphone.device, microphone.name))
        .unzip();
    let device = named
        .or_else(|| host.default_input_device())
        .ok_or_else(|| cpal::Error::from(ErrorKind::DeviceNotAvailable))?;
    let config = StreamConfig {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        buffer_size: BufferSize::Default,
    };
    let stream = device.build_input_stream::<f32, _, _>(
        config,
        move |data, _| sink(data),
        move |err| match err.kind() {
            _ if closed_by_us.load(Ordering::Acquire) => {}
            // Glitches the stream survives: logged, and the dictation goes on.
            ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => {
                eprintln!("yawp: microphone: {err}");
            }
            _ => fail(err.to_string()),
        },
        None,
    )?;
    stream.play()?;
    Ok(Microphone {
        stream: Some(stream),
        closing,
        name,
    })
}

#[cfg(test)]
mod tests {
    use cpal::DeviceDirection::{Duplex, Input};

    use super::{Kind, described, kind};

    #[test]
    fn the_default_microphone_is_named_as_the_sound_server_describes_it() {
        let inspected = "id 65, type PipeWire:Interface:Node\n    api.alsa.path = \"hw:0,6\"\n  \
                         * node.description = \"Digital Microphone\"\n  * node.name = \"alsa\"\n";
        assert_eq!(described(inspected).as_deref(), Some("Digital Microphone"));
        assert_eq!(described("Translate ID error"), None);
    }

    /// Node names and drivers as `PipeWire` 1.6 gave them with earbuds connected.
    #[test]
    fn earbuds_are_microphones_and_their_speakers_are_not() {
        let earbuds = "bluez_input.00:11:22:33:44:55";
        assert_eq!(kind(Input, false, earbuds), Some(Kind::StandIn));
        assert_eq!(
            kind(Input, true, "bluez_input.00_11_22_33_44_55.0"),
            Some(Kind::Driven)
        );
        assert_eq!(kind(Duplex, true, "bluez_output.00_11_22_33_44_55.1"), None);
        assert_eq!(kind(Input, true, "alsa_input.pci-0"), Some(Kind::Driven));
        assert_eq!(kind(Input, false, "input_default"), None);
        assert_eq!(kind(Input, false, "another-program"), None);
    }

    /// Prints how soon the microphone in `YAWP_TEST_MIC` (or the default) is
    /// heard and how loud it is. Keeps no audio.
    #[test]
    #[ignore = "needs a microphone"]
    fn measures_a_microphone() -> Result<(), Box<dyn std::error::Error>> {
        let name = std::env::var("YAWP_TEST_MIC").ok();
        let (heard, pieces) = std::sync::mpsc::channel();
        let began = std::time::Instant::now();
        let microphone = super::start(
            name.as_deref(),
            move |piece| {
                #[expect(clippy::cast_precision_loss, reason = "audio pieces are short")]
                let mean = piece.iter().map(|s| s * s).sum::<f32>() / piece.len().max(1) as f32;
                let _ = heard.send((began.elapsed(), mean.sqrt()));
            },
            |why| eprintln!("failed: {why}"),
        )?;
        std::thread::sleep(std::time::Duration::from_secs(5));
        drop(microphone);
        let all: Vec<_> = pieces.iter().collect();
        let mut levels: Vec<f32> = all.iter().map(|(_, l)| *l).filter(|l| *l > 0.0).collect();
        levels.sort_by(f32::total_cmp);
        let decibels = |part: usize| {
            levels
                .get(levels.len() * part / 100)
                .map(|l| 20.0 * l.log10())
        };
        eprintln!(
            "first piece {:?}, first sound {:?}, dBFS at 10/50/90%: {:?} {:?} {:?}",
            all.first().map(|(at, _)| at),
            all.iter().find(|(_, l)| *l > 0.0).map(|(at, _)| at),
            decibels(10),
            decibels(50),
            decibels(90),
        );
        Ok(())
    }

    /// Lists this machine's microphones without opening any. Needs a sound
    /// server, so it runs only on request: `cargo test -- --ignored microphones`.
    #[test]
    #[ignore = "needs the machine's sound server"]
    fn lists_microphones() {
        let names = super::microphones();
        eprintln!("{names:#?}");
        assert!(names.iter().all(|name| !name.is_empty()));
    }

    /// Opens and closes the microphone named in `YAWP_TEST_MIC` (a virtual one will
    /// do), which once made every dictation with a chosen microphone fail:
    /// `YAWP_TEST_MIC=... cargo test -- --ignored closing_a_chosen`.
    #[test]
    #[ignore = "needs a microphone"]
    fn closing_a_chosen_microphone_is_not_a_failure() -> Result<(), Box<dyn std::error::Error>> {
        let name = std::env::var("YAWP_TEST_MIC")?;
        let (heard, pieces) = std::sync::mpsc::channel();
        let (failed, failures) = std::sync::mpsc::channel();
        let microphone = super::start(
            Some(&name),
            move |_| {
                let _ = heard.send(());
            },
            move |why| drop(failed.send(why)),
        )?;
        pieces.recv_timeout(std::time::Duration::from_secs(3))?;
        drop(microphone);
        assert_eq!(failures.try_recv().ok(), None);
        Ok(())
    }
}
