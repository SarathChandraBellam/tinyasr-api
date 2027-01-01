# TinyASR speech-to-text API

Send a finished voice note to `POST /api/transcribe` and get back JSON with its transcript. The Rust function runs Telegram’s TinyASR model in-process. Cargo downloads and verifies the pinned model and voice activity detector at build time using `curl`. Builds reuse the verified files in `target/tinyasr-models`. Set `TINYASR_MODEL_CACHE_DIR` to retain them elsewhere across clean builds. The compiled binaries embed both assets and load them once per process.

[API usage](#request) · [On-device dictation](#on-device-dictation) · [Benchmark report](REPORT.md)

## Run locally

With Rust stable and `curl` installed, run:

```bash
read -rsp 'API token: ' TINYASR_API_TOKEN
echo
export TINYASR_API_TOKEN
cargo run --release --locked --bin transcribe
```

Enter a long random token that you can also use in a second shell. The local Vercel runtime listens on `127.0.0.1:3000`. Set `VERCEL_DEV_PORT` before starting the process to change the port.

## Request

Send the file bytes as the request body. For Telegram bot integrations, download the voice file through Telegram Bot API and forward those bytes from your backend. Keep both tokens on the backend.

```bash
curl --fail-with-body 'http://127.0.0.1:3000/api/transcribe?language=en' \
  -H "Authorization: Bearer ${TINYASR_API_TOKEN}" \
  -H 'Content-Type: audio/ogg' \
  --data-binary @voice.ogg
```

```json
{
  "text": "Hello. This is a speech recognition test.",
  "language": "en",
  "duration_seconds": 8.0
}
```

| Setting | Value |
| --- | --- |
| Formats | Ogg/Opus with one mono or stereo stream, or WAV with 16 kHz, mono, signed 16-bit PCM |
| `language` | `en` (default), `ru`, or `uk` |
| Limits | 4,000,000 upload bytes and 120 seconds of decoded audio |
| Errors | `400` invalid audio or query, `401` bad token, `405` wrong method, `413` audio or upload too large, `415` unsupported format, `429` instance busy with `Retry-After: 1`, `500` internal failure |

A clip without detected speech returns an empty `text` field. Results are synchronous. Audio and transcripts are handled in memory and omitted from application logs. Requests are authenticated with a shared bearer token.

Convert other formats to supported WAV with FFmpeg if needed:

```bash
ffmpeg -i input.m4a -ac 1 -ar 16000 -c:a pcm_s16le voice.wav
```

### Call the hosted API

Send audio to the production endpoint:

```text
https://tinyasr-api-sarath-chandra-bellams-projects.vercel.app/api/transcribe
```

Set `TINYASR_API_TOKEN` in your shell to your API bearer token. If you are signed in to the Vercel CLI with project access, `vercel curl` handles Deployment Protection:

```bash
npx vercel@latest curl '/api/transcribe?language=en' \
  --deployment https://tinyasr-api-sarath-chandra-bellams-projects.vercel.app -- \
  --fail-with-body \
  -H "Authorization: Bearer ${TINYASR_API_TOKEN}" \
  -H 'Content-Type: audio/ogg' \
  --data-binary @voice.ogg
```

An automated backend can use an authorized Vercel bypass secret in the `x-vercel-protection-bypass` header alongside the API bearer token. Keep both credentials on the backend. [Vercel protection bypass](https://vercel.com/docs/deployment-protection/methods-to-bypass-deployment-protection/protection-bypass-automation)

### Repeat uploads

Identical audio bytes with the same language and normalized content type reuse a successful transcript for up to five minutes on the same warm API instance. Concurrent matches on that instance share one transcription. The cache keeps up to 128 results, never stores upload bytes, and is scoped to this deployment's single backend bearer token. Cold starts and different instances have separate caches. If your backend handles sensitive audio, send `Cache-Control: no-store` on the request to skip reuse and storage. Successful responses include `X-TinyASR-Cache` with `MISS`, `HIT`, `COALESCED`, or `BYPASS`.

## On-device dictation

Use `tinyasr_api::dictation::Dictation` from Rust. Embed the library with Cargo’s `default-features = false` to omit the HTTP server dependencies. Create one session per recording, pass mono 16 kHz float PCM chunks to `push` as they arrive, then call `finish`. Partial updates contain the full display text and can revise recent words. The final update contains the complete transcript. Successive sessions reuse the loaded model.

The standalone harness accepts streamed signed 16-bit little-endian PCM and emits one JSON object per line. For example, to play a fixture into it at recording speed:

```bash
cargo build --release --locked --bin dictate
ffmpeg -re -i voice.ogg -ac 1 -ar 16000 -f s16le - | target/release/dictate en
```

The dictation harness runs locally or can be embedded in an app. The Vercel route takes complete file uploads.

## Deploy to Vercel

Vercel’s [Rust runtime](https://vercel.com/docs/functions/runtimes/rust) discovers `api/transcribe.rs` via the Cargo binary entry. In the Vercel project, use the repository root, retain the detected Rust runtime, and set `TINYASR_API_TOKEN` as an environment variable for each environment you will use. The `vercel.json` configuration gives this function 60 seconds.

For a CLI preview, run `npx vercel@latest link`, add the variable with `npx vercel@latest env add TINYASR_API_TOKEN preview`, then run `npx vercel@latest deploy`. Use its HTTPS URL in place of the localhost URL above. If Vercel Deployment Protection is enabled on the preview, the API client also needs authorized preview access. Use a separate project variable for production and deploy with `--prod` when ready.

See the [Hobby capacity report](REPORT.md) for quotas, benchmark results, and scaling estimates.
