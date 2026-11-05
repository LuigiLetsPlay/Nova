//! PC-Ton mithören über WASAPI-Loopback (Windows): Nova hört, was aus Lautsprecher oder Headset kommt,
//! ohne Browser-Freigabe.

use nova_core::hearing::AudioCapture;

pub struct Loopback;

#[cfg(windows)]
impl AudioCapture for Loopback {
    fn capture(&self, sink: &mut dyn FnMut(&[f32]) -> bool) -> Result<(), String> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        use nova_core::hearing::Resampler;
        use std::sync::mpsc;
        use std::time::Duration;

        let host = cpal::default_host();
        let device = host.default_output_device().ok_or("Kein Ausgabegerät gefunden")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let mut resampler = Resampler::new(config.sample_rate.0, config.channels);
        let (tx, rx) = mpsc::channel::<Vec<f32>>();
        let err = |e| log::warn!("PC-Ton: {e}");
        // Ein Eingabe-Stream auf dem Ausgabegerät = Loopback (WASAPI)
        let stream = match format {
            cpal::SampleFormat::F32 => device.build_input_stream(
                &config,
                move |data: &[f32], _: &_| {
                    let _ = tx.send(data.to_vec());
                },
                err,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_input_stream(
                &config,
                move |data: &[i16], _: &_| {
                    let _ = tx.send(data.iter().map(|s| *s as f32 / 32768.0).collect());
                },
                err,
                None,
            ),
            other => return Err(format!("Tonformat {other:?} wird nicht unterstützt")),
        }
        .map_err(|e| format!("PC-Ton lässt sich nicht aufnehmen: {e}"))?;
        stream.play().map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        loop {
            let keep_going = match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(data) => {
                    out.clear();
                    resampler.process(&data, &mut out);
                    sink(&out)
                }
                Err(mpsc::RecvTimeoutError::Timeout) => sink(&[]),
                Err(mpsc::RecvTimeoutError::Disconnected) => false,
            };
            if !keep_going {
                break;
            }
        }
        drop(stream);
        Ok(())
    }
}

#[cfg(not(windows))]
impl AudioCapture for Loopback {
    fn capture(&self, _: &mut dyn FnMut(&[f32]) -> bool) -> Result<(), String> {
        Err("PC-Ton mithören gibt es bisher nur unter Windows.".into())
    }
}
