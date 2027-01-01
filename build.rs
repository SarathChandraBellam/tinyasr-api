use std::{
    env, fs, io,
    path::PathBuf,
    process::{self, Command},
};

use sha2::{Digest, Sha256};

const REVISION: &str = "0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239";
const MODEL_URL: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=TINYASR_MODEL_CACHE_DIR");
    let manifest =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory"));
    let cache = env::var_os("TINYASR_MODEL_CACHE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest.join("target/tinyasr-models"));
    let cache = manifest.join(cache).join(REVISION);
    fs::create_dir_all(&cache).expect("could not create TinyASR model cache");

    for (variable, name, checksum) in [
        (
            "TINYASR_ASR_ASSET",
            "en-ru-uk.tzf.gz",
            "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53",
        ),
        (
            "TINYASR_VAD_ASSET",
            "silero_vad.onnx.gz",
            "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
        ),
    ] {
        let path = cache.join(name);
        let valid = fs::File::open(&path)
            .ok()
            .is_some_and(|file| matches_checksum(file, checksum));
        if !valid {
            let partial = cache.join(format!("{name}.{}.partial", process::id()));
            let status = Command::new("curl")
                .args([
                    "--fail",
                    "--silent",
                    "--show-error",
                    "--location",
                    "--retry",
                    "3",
                    "--max-time",
                    "120",
                    "--output",
                ])
                .arg(&partial)
                .arg(format!("{MODEL_URL}/{REVISION}/models/{name}"))
                .status()
                .expect("curl is required to download missing TinyASR weights");
            let verified = status.success()
                && fs::File::open(&partial)
                    .ok()
                    .is_some_and(|file| matches_checksum(file, checksum));
            if !verified {
                let _ = fs::remove_file(partial);
                panic!("could not download and verify TinyASR asset {name}");
            }
            fs::rename(partial, &path).expect("could not store TinyASR build asset");
        }
        println!("cargo:rerun-if-changed={}", path.display());
        println!("cargo:rustc-env={variable}={}", path.display());
    }
}

fn matches_checksum(mut file: fs::File, expected: &str) -> bool {
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash).is_ok() && format!("{:x}", hash.finalize()) == expected
}
