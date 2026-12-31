mod audio;

use std::{io::Read, sync::OnceLock};

use flate2::read::GzDecoder;
use http::{Method, StatusCode, header};
use http_body_util::{BodyExt, LengthLimitError, Limited};
use serde::Serialize;
use serde_json::json;
use subtle::ConstantTimeEq;
use tinyasr::{Files, Models, Transcription};
use tokio::sync::Semaphore;
use vercel_runtime::{Request, Response, ResponseBody};

pub const MAX_BYTES: usize = 4_000_000;

const ASR: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/en-ru-uk.tzf.gz"));
const VAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/silero_vad.onnx.gz"));
static MODELS: OnceLock<Result<Models, String>> = OnceLock::new();
static WORKER: Semaphore = Semaphore::const_new(1);

#[derive(Debug)]
struct ApiError(StatusCode, &'static str);

impl ApiError {
    fn bad_request(message: &'static str) -> Self {
        Self(StatusCode::BAD_REQUEST, message)
    }

    fn unsupported(message: &'static str) -> Self {
        Self(StatusCode::UNSUPPORTED_MEDIA_TYPE, message)
    }

    fn too_large(message: &'static str) -> Self {
        Self(StatusCode::PAYLOAD_TOO_LARGE, message)
    }

    fn internal() -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, "Transcription failed")
    }
}

#[derive(Serialize)]
struct Transcript {
    text: String,
    language: &'static str,
    duration_seconds: f64,
}

pub async fn handle(request: Request) -> Response<ResponseBody> {
    match transcribe(request).await {
        Ok(transcript) => response(StatusCode::OK, json!(transcript)),
        Err(ApiError(status, message)) => response(status, json!({ "error": message })),
    }
}

fn response(status: StatusCode, value: serde_json::Value) -> Response<ResponseBody> {
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "no-store");
    if status == StatusCode::METHOD_NOT_ALLOWED {
        builder = builder.header(header::ALLOW, "POST");
    }
    if status == StatusCode::UNAUTHORIZED {
        builder = builder.header(header::WWW_AUTHENTICATE, "Bearer");
    }
    if status == StatusCode::TOO_MANY_REQUESTS {
        builder = builder.header(header::RETRY_AFTER, "1");
    }
    builder
        .body(ResponseBody::from(value))
        .expect("valid response")
}

async fn transcribe(request: Request) -> Result<Transcript, ApiError> {
    let (parts, body) = request.into_parts();
    if parts.uri.path() != "/api/transcribe" {
        return Err(ApiError(StatusCode::NOT_FOUND, "Use /api/transcribe"));
    }
    if parts.method != Method::POST {
        return Err(ApiError(StatusCode::METHOD_NOT_ALLOWED, "Use POST"));
    }

    let token = std::env::var("TINYASR_API_TOKEN")
        .ok()
        .filter(|token| !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_graphic()))
        .ok_or_else(|| {
            eprintln!("TINYASR_API_TOKEN is missing or invalid");
            ApiError::internal()
        })?;
    let authorized = parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .is_some_and(|(scheme, value)| {
            scheme.eq_ignore_ascii_case("Bearer")
                && bool::from(value.as_bytes().ct_eq(token.as_bytes()))
        });
    if !authorized {
        return Err(ApiError(
            StatusCode::UNAUTHORIZED,
            "A valid bearer token is required",
        ));
    }

    let language = match parts.uri.query() {
        None | Some("" | "language=en") => "en",
        Some("language=ru") => "ru",
        Some("language=uk") => "uk",
        _ => {
            return Err(ApiError::bad_request(
                "Use language=en, language=ru, or language=uk",
            ));
        }
    };
    let content_type = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("application/octet-stream")
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();

    let body = Limited::new(body, MAX_BYTES)
        .collect()
        .await
        .map_err(|error| {
            if error.is::<LengthLimitError>() {
                ApiError::too_large("Upload exceeds 4,000,000 bytes")
            } else {
                ApiError::bad_request("Could not read request body")
            }
        })?
        .to_bytes();

    let permit = WORKER.try_acquire().map_err(|_| {
        ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "This instance is busy. Retry shortly.",
        )
    })?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let audio = audio::decode(&body, &content_type)?;
        let models = MODELS.get_or_init(load_models).as_ref().map_err(|err| {
            eprintln!("TinyASR initialization failed: {err}");
            ApiError::internal()
        })?;

        let mut text = String::new();
        for word in Transcription::new(models, &audio, &[language], tinyasr::DEFAULT_BEAM).flatten()
        {
            if !text.is_empty() && !word.join {
                text.push(' ');
            }
            text.push_str(&word.text);
        }

        Ok(Transcript {
            text,
            language,
            duration_seconds: audio.len() as f64 / f64::from(tinyasr::SAMPLE_RATE),
        })
    })
    .await
    .map_err(|err| {
        eprintln!("TinyASR worker failed: {err}");
        ApiError::internal()
    })?
}

fn load_models() -> Result<Models, String> {
    let mut asr = Vec::new();
    let mut vad = Vec::new();
    GzDecoder::new(ASR)
        .read_to_end(&mut asr)
        .map_err(|error| error.to_string())?;
    GzDecoder::new(VAD)
        .read_to_end(&mut vad)
        .map_err(|error| error.to_string())?;
    let models = Models::load(Files {
        asr: &asr,
        vad: &vad,
    })
    .map_err(str::to_owned)?;
    if !["en", "ru", "uk"]
        .iter()
        .all(|language| models.langs().contains(language))
    {
        return Err("Unexpected TinyASR language pack".into());
    }
    Ok(models)
}
