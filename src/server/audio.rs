use std::io::Cursor;

use hound::{SampleFormat, WavReader};
use ogg::PacketReader;
use opus_decoder::OpusDecoder;
use tinyasr::SAMPLE_RATE;

use super::ApiError;

const MAX_SECONDS: usize = 120;
const MAX_SAMPLES: usize = MAX_SECONDS * SAMPLE_RATE as usize;

pub fn decode(data: &[u8], content_type: &str) -> Result<Vec<f32>, ApiError> {
    let samples = match content_type {
        "audio/ogg" | "application/ogg" | "audio/opus" => ogg_opus(data)?,
        "audio/wav" | "audio/x-wav" => pcm_wav(data)?,
        "application/octet-stream" if data.starts_with(b"OggS") => ogg_opus(data)?,
        "application/octet-stream" if data.starts_with(b"RIFF") => pcm_wav(data)?,
        _ => {
            return Err(ApiError::unsupported(
                "Send Ogg/Opus or 16 kHz mono PCM WAV",
            ));
        }
    };
    if samples.is_empty() {
        return Err(ApiError::bad_request("Audio contains no samples"));
    }
    if samples.len() > MAX_SAMPLES {
        return Err(ApiError::too_large("Audio exceeds 120 seconds"));
    }
    Ok(samples)
}

fn pcm_wav(data: &[u8]) -> Result<Vec<f32>, ApiError> {
    let invalid = || ApiError::bad_request("Invalid WAV audio");
    let mut wav = WavReader::new(Cursor::new(data)).map_err(|_| invalid())?;
    let spec = wav.spec();
    if spec.sample_rate != SAMPLE_RATE
        || spec.channels != 1
        || spec.sample_format != SampleFormat::Int
        || spec.bits_per_sample != 16
    {
        return Err(ApiError::unsupported(
            "WAV must be 16 kHz mono signed 16-bit PCM",
        ));
    }
    if wav.duration() as usize > MAX_SAMPLES {
        return Err(ApiError::too_large("Audio exceeds 120 seconds"));
    }
    wav.samples::<i16>()
        .map(|sample| {
            sample
                .map(|n| f32::from(n) / 32768.0)
                .map_err(|_| invalid())
        })
        .collect()
}

fn ogg_opus(data: &[u8]) -> Result<Vec<f32>, ApiError> {
    let invalid = || ApiError::bad_request("Invalid or truncated Ogg/Opus audio");
    let mut ogg = PacketReader::new(Cursor::new(data));
    let header = ogg.read_packet_expected().map_err(|_| invalid())?;
    let info = &header.data;
    if !header.first_in_stream()
        || info.len() < 19
        || &info[..8] != b"OpusHead"
        || info[8] != 1
        || !matches!(info[9], 1 | 2)
        || info[18] != 0
    {
        return Err(ApiError::unsupported(
            "Ogg must contain plain mono or stereo Opus",
        ));
    }
    let serial = header.stream_serial();
    let tags = ogg.read_packet_expected().map_err(|_| invalid())?;
    if tags.stream_serial() != serial || !tags.data.starts_with(b"OpusTags") {
        return Err(invalid());
    }

    // Opus container timestamps always use 48 kHz units. Decode directly at 16 kHz.
    let pre_skip = u16::from_le_bytes([info[10], info[11]]) as usize;
    let trim_start = pre_skip.div_ceil(3);
    let gain_db = f32::from(i16::from_le_bytes([info[16], info[17]])) / 256.0;
    let gain = 10_f32.powf(gain_db / 20.0);
    let mut decoder = OpusDecoder::new(SAMPLE_RATE, 1).map_err(|_| ApiError::internal())?;
    let mut frame = vec![0.0; decoder.max_frame_size_per_channel()];
    let mut samples = Vec::new();

    while let Some(packet) = ogg.read_packet().map_err(|_| invalid())? {
        if packet.stream_serial() != serial || packet.data.is_empty() {
            return Err(invalid());
        }
        let len = decoder
            .decode_float(&packet.data, &mut frame, false)
            .map_err(|_| invalid())?;
        if packet.last_in_stream() {
            let end = usize::try_from(packet.absgp_page() / 3).map_err(|_| invalid())?;
            if end < trim_start || end > samples.len() + len {
                return Err(invalid());
            }
            samples.extend_from_slice(&frame[..len]);
            samples.truncate(end);
            if ogg.read_packet().map_err(|_| invalid())?.is_some() {
                return Err(ApiError::unsupported("Send one Opus stream per request"));
            }
            samples.drain(..trim_start);
            for sample in &mut samples {
                *sample = (*sample * gain).clamp(-1.0, 1.0);
            }
            return Ok(samples);
        }
        if samples.len() + len > MAX_SAMPLES + trim_start {
            return Err(ApiError::too_large("Audio exceeds 120 seconds"));
        }
        samples.extend_from_slice(&frame[..len]);
    }
    Err(invalid())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm_wav(samples: &[i16], sample_rate: u32, channels: u16) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut wav = Vec::with_capacity(44 + samples.len() * 2);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
        wav.extend_from_slice(&(channels * 2).to_le_bytes());
        wav.extend_from_slice(&16_u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        for sample in samples {
            wav.extend_from_slice(&sample.to_le_bytes());
        }
        wav
    }

    #[test]
    fn accepts_16khz_mono_pcm_wav() {
        let wav = pcm_wav(&[0, 1, -1, 2], SAMPLE_RATE, 1);
        let samples = decode(&wav, "audio/wav").expect("valid wav");
        assert_eq!(samples.len(), 4);
    }

    #[test]
    fn rejects_unsupported_content_type() {
        let error = decode(b"not audio", "audio/mpeg").unwrap_err();
        assert_eq!(error.0, http::StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    #[test]
    fn rejects_wav_with_wrong_format() {
        let wav = pcm_wav(&[0, 1], 44_100, 1);
        let error = decode(&wav, "audio/wav").unwrap_err();
        assert_eq!(error.0, http::StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    #[test]
    fn rejects_audio_longer_than_120_seconds() {
        let wav = pcm_wav(&vec![0; MAX_SAMPLES + 1], SAMPLE_RATE, 1);
        let error = decode(&wav, "audio/wav").unwrap_err();
        assert_eq!(error.0, http::StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(error.1, "Audio exceeds 120 seconds");
    }
}
