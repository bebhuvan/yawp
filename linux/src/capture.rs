//! Microphone capture. The sound server (`PipeWire`) is asked for 16 kHz mono
//! float samples directly, so it does the resampling with its own filters.

use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use cpal::{
    BufferSize, DeviceDirection, ErrorKind, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use yawp_core::SAMPLE_RATE;

/// The names of the microphones connected now, as the sound server gives them.
pub fn microphones() -> Vec<String> {
    let devices = match cpal::default_host().input_devices() {
        Ok(devices) => devices,
        Err(e) => {
            eprintln!("yawp: cannot list microphones: {e}");
            return Vec::new();
        }
    };
    // The sound server also offers speakers' monitors and stand-ins such as
    // "default_input"; only real recording devices have an input-only node
    // with a driver behind it.
    let mut names: Vec<String> = devices
        .filter_map(|device| device.description().ok())
        .filter(|d| d.direction() == DeviceDirection::Input && d.driver().is_some())
        .map(|description| description.name().to_owned())
        .collect();
    names.dedup();
    names
}

/// An open microphone. Dropping it closes the device and waits for its thread.
pub struct Microphone {
    /// Taken only when dropping.
    stream: Option<Stream>,
    closing: Arc<AtomicBool>,
}

#[cfg(test)]
impl Microphone {
    /// One that hears nothing, for tests without a device.
    pub fn closed() -> Self {
        Self {
            stream: None,
            closing: Arc::default(),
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
        let found = host.input_devices().ok()?.find(|device| {
            device
                .description()
                .is_ok_and(|description| description.name() == name)
        });
        if found.is_none() {
            eprintln!("yawp: microphone '{name}' is not connected; using the default");
        }
        found
    });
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
    })
}

#[cfg(test)]
mod tests {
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
