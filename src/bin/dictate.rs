use std::io::{self, Read, Write};

use tinyasr_api::dictation::{Dictation, SAMPLE_RATE, Update};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let language = args.next().unwrap_or_else(|| "en".into());
    if matches!(language.as_str(), "--help" | "-h") {
        eprintln!(
            "Usage: dictate [en|ru|uk]\nReads 16 kHz mono signed 16-bit little-endian PCM from stdin and writes NDJSON."
        );
        return Ok(());
    }
    if args.next().is_some() {
        return Err("Usage: dictate [en|ru|uk]".into());
    }

    let mut dictation = Dictation::new(&language)?;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut bytes = [0_u8; SAMPLE_RATE as usize / 10 * 2];
    let mut samples = Vec::with_capacity(bytes.len() / 2);
    loop {
        let mut count = 0;
        while count < bytes.len() {
            let read = input.read(&mut bytes[count..])?;
            if read == 0 {
                break;
            }
            count += read;
        }
        if count == 0 {
            break;
        }
        if count % 2 != 0 {
            return Err("PCM ended mid-sample".into());
        }
        samples.clear();
        samples.extend(
            bytes[..count]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&sample| f32::from(i16::from_le_bytes(sample)) / 32768.0),
        );
        if let Some(update) = dictation.push(&samples) {
            emit(&mut output, &update)?;
        }
    }
    emit(&mut output, &dictation.finish())?;
    Ok(())
}

fn emit(output: &mut impl Write, update: &Update) -> Result<(), Box<dyn std::error::Error>> {
    serde_json::to_writer(&mut *output, update)?;
    output.write_all(b"\n")?;
    output.flush()?;
    Ok(())
}
