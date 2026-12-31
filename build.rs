use std::{env, fs, path::PathBuf, process::Command};

const MODEL_BASE: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let output_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo did not set OUT_DIR"));

    for name in ["en-ru-uk.tzf.gz", "silero_vad.onnx.gz"] {
        let file = output_dir.join(name);
        if file.is_file() {
            continue;
        }
        let partial = output_dir.join(format!("{name}.partial"));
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
            .arg(format!("{MODEL_BASE}/{name}"))
            .status()
            .expect("curl is required to fetch TinyASR weights at build time");
        assert!(status.success(), "could not download TinyASR asset {name}");
        fs::rename(partial, file).expect("could not store TinyASR build asset");
    }
}
