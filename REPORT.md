# TinyASR on Vercel Hobby

Vercel’s official Rust Functions runtime is in beta and available on all plans. A short-clip speech-to-text API can run directly on Hobby. This implementation bundles one compressed TinyASR language pack and Silero VAD at build time, loads the models once per instance, and runs inference on a single CPU thread. The API accepts raw Telegram-style Ogg/Opus and 16 kHz mono WAV. Its bundled languages are English, Russian, and Ukrainian. Vercel allows Hobby for personal or non-commercial use. [Rust runtime](https://vercel.com/docs/functions/runtimes/rust) · [Vercel terms](https://vercel.com/legal/terms) · [TinyASR model card](https://huggingface.co/TelegramMessenger/TinyASR)

## Live Vercel benchmark

The production Rust function in Vercel's Washington, D.C. region was tested at 2026-12-31 19:16:29 UTC from the Codex Cloud workspace. The same synthetic English samples from the local benchmark were sent as Ogg/Opus over HTTPS. The stopwatch is curl's total request time, including network, TLS, upload, inference and response transfer. It excludes the Vercel CLI's setup time. [Production endpoint](https://tinyasr-api-sarath-chandra-bellams-projects.vercel.app/api/transcribe)

| Clip length | Requests | Median | Min–max | Audio seconds per request second |
| ---: | ---: | ---: | ---: | ---: |
| 8 s | 8 | 1.40 s | 1.39–2.03 s | 5.7× |
| 32 s | 8 | 4.98 s | 4.81–6.02 s | 6.4× |
| 64 s | 8 | 9.01 s | 8.87–9.69 s | 7.1× |
| 120 s | 3 | 15.79 s | 15.57–16.98 s | 7.6× |

The first successful 8-second request on the production deployment took **3.09 s**. Both Ogg/Opus and WAV returned HTTP 200 with English text and the expected audio length. A request that cleared Vercel's deployment protection but omitted the application token returned HTTP 401. The public endpoint redirects requests lacking Vercel authorization.

Requests were sequential and the service may move requests between instances. This is a latency benchmark for a single client, not a concurrency or accuracy benchmark. Vercel bills active CPU separately. Use the local CPU-based sizing estimates below until you have Vercel usage readings for a representative batch.

## Optimized production deployment

A 32-second English Ogg/Opus clip took **5.48 s** on its first upload to the production endpoint. Three identical uploads returned a cache hit and the same transcript, with a median of **1.52 s** end to end. Locally, concurrent identical requests shared one inference, and production returned a fresh result with `X-TinyASR-Cache: BYPASS` when asked to skip storage and reuse.

The on-device harness emitted its first partial at **0.91 s** in a local real-time playback of the 8-second fixture, then returned a final transcript after the clip finished. That observation measures one synthetic English sample on the development machine. See the [README](README.md) for the streaming PCM contract and cache scope.

## Free allowance and platform limits

| Resource | Hobby allowance or limit | Implication |
| --- | --- | --- |
| Active CPU | 4 CPU hours (14,400 CPU seconds) | Likely the first limit for regular transcription |
| Provisioned memory | 360 GB-hours | At 2 GB, about 180 instance-hours spent handling requests |
| Function invocations | 1,000,000 | Errors and retries also count |
| Fast Data Transfer | 100 GB | Small compressed voice notes and JSON responses keep transfer low |
| Function instance | 2 GB and 1 vCPU | The API runs one inference at a time per instance |
| Function duration | Up to 300 seconds | This project sets 60 seconds per invocation and a 120-second input-audio limit |
| HTTP request body | 4.5 MB default | The application enforces 4,000,000 bytes |
| Standard function bundle | 250 MB uncompressed, including runtime layers | Bundle a small selection of language packs within the cap |

Vercel can pause a Hobby team when its allowance is exhausted. Other projects using the same allowance reduce the budget available here. The Rust runtime’s feature table indicates that request metrics are unavailable, so compare the team’s Usage totals before and after a representative test batch. [Hobby plan](https://vercel.com/docs/plans/hobby) · [Functions limits](https://vercel.com/docs/functions/limitations) · [Usage and pricing](https://vercel.com/docs/functions/usage-and-pricing) · [Rust feature support](https://vercel.com/docs/functions/runtimes/rust#feature-support)

## Local benchmark

The release-built Rust function handled HTTP uploads on Linux x86-64 (AMD EPYC 7763). The input was synthetic English speech with pauses, encoded as mono Ogg/Opus at a target 24 kbps. The longer fixtures repeat the same speech. The table uses the median of three warm requests per clip length. CPU time is the change in process user and system time measured from Linux process counters, including request handling and audio decoding. This is a sizing estimate; actual Vercel CPU, cold starts, and speech patterns can change the result.

| Ogg/Opus length | Warm CPU per clip | Warm wall time | Clips per Hobby CPU allowance |
| ---: | ---: | ---: | ---: |
| 8 seconds | 0.73 s | 0.74 s | ~19,700 |
| 32 seconds | 3.68 s | 3.68 s | ~3,900 |
| 64 seconds | 7.78 s | 7.82 s | ~1,850 |
| 120 seconds | 12.75 s | 12.78 s | ~1,130 |

The first 8-second request used 1.26 CPU-seconds and took 1.27 seconds with a cold model. For 32-second clips, the local warm measurement implies about **35 audio hours** per allowance period. At twice that CPU cost, budget for about **1,950 clips** or **17 audio hours**. The process peaked at about 162 MiB of resident memory during the local test suite. Vercel meters the full 2 GB provisioned per active instance. The 39 MB release binary includes both compressed model assets.

## Capacity by CPU cost

Divide 14,400 by CPU seconds per successful request to estimate the number of clips covered by Hobby before other usage. Use the measured end-to-end CPU cost, including decoding and a representative share of cold starts. These numbers assume the entire CPU allowance goes to the API.

| Average CPU time per clip | Clips per allowance period | Daily average over 30 days |
| ---: | ---: | ---: |
| 0.25 s | 57,600 | 1,920 |
| 0.50 s | 28,800 | 960 |
| 1.00 s | 14,400 | 480 |
| 2.00 s | 7,200 | 240 |
| 5.00 s | 2,880 | 96 |
| 10.00 s | 1,440 | 48 |

Vercel scales instances as load increases. Per-instance throughput is roughly the reciprocal of the request processing time in seconds. For example, a 1-second clip-processing time gives about one request per second per instance. When an instance already has an inference running, the API returns `429` with `Retry-After: 1`. A client handling bursts should retry with jitter. Additional instances help with simultaneous requests and draw from the same CPU allowance. [Fluid compute](https://vercel.com/docs/fluid-compute)

Longer files or jobs that need guaranteed processing can use direct upload to object storage and a queued worker. This build handles synchronous short clips. Check the [README](README.md) for setup and deployment.
