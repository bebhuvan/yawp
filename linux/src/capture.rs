//! Microphone capture. The sound server (`PipeWire`) is asked for 16 kHz mono
//! float samples directly, so it does the resampling with its own filters.

use cpal::{
    BufferSize, ErrorKind, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use yawp_core::SAMPLE_RATE;

/// Opens the default microphone. Every piece of audio goes to `sink` on the
/// audio thread as it arrives; an error that ends the recording goes to `fail`.
/// Dropping the returned stream closes the device and waits for its thread.
pub fn start(
    mut sink: impl FnMut(&[f32]) + Send + 'static,
    mut fail: impl FnMut(String) + Send + 'static,
) -> Result<Stream, cpal::Error> {
    let device = cpal::default_host()
        .default_input_device()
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
            // Glitches the stream survives: logged, and the dictation goes on.
            ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => {
                eprintln!("yawp: microphone: {err}");
            }
            _ => fail(err.to_string()),
        },
        None,
    )?;
    stream.play()?;
    Ok(stream)
}
