use std::{
    env,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    sync::{Mutex, OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};

const SAMPLE_RATE: u32 = 16_000;

struct Server {
    child: Mutex<Child>,
    port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

struct HttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl HttpResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

fn server() -> &'static Server {
    static SERVER: OnceLock<Server> = OnceLock::new();
    SERVER.get_or_init(|| {
        let port = TcpListener::bind("127.0.0.1:0")
            .expect("free port")
            .local_addr()
            .expect("local addr")
            .port();
        let mut command = Command::new(env!("CARGO_BIN_EXE_transcribe"));
        command
            .env("VERCEL_DEV_PORT", port.to_string())
            .env_remove("TINYASR_API_TOKEN")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = command.spawn().expect("start transcribe");
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return Server {
                    child: Mutex::new(child),
                    port,
                };
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("transcribe server did not start");
    })
}

fn request_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn pcm_wav(sample_count: usize, fill: i16) -> Vec<u8> {
    let samples = vec![fill; sample_count];
    let data_len = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + samples.len() * 2);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

fn request(method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> HttpResponse {
    request_started(method, path, headers, body, None)
}

fn request_started(
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    started: Option<mpsc::Sender<()>>,
) -> HttpResponse {
    let server = server();
    let mut stream = TcpStream::connect(("127.0.0.1", server.port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .expect("read timeout");
    let mut payload = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        payload.push_str(&format!("{name}: {value}\r\n"));
    }
    payload.push_str("\r\n");
    stream.write_all(payload.as_bytes()).expect("write headers");
    stream.write_all(body).expect("write body");
    if let Some(started) = started {
        let _ = started.send(());
    }
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read response");
    parse_response(&raw)
}

fn parse_response(raw: &[u8]) -> HttpResponse {
    let text = String::from_utf8_lossy(raw);
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_ref(), ""));
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .expect("status code");
    let headers = lines
        .filter_map(|line| {
            line.split_once(':')
                .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        })
        .collect();
    HttpResponse {
        status,
        headers,
        body: body.to_string(),
    }
}

#[test]
fn post_without_authorization_succeeds() {
    let _guard = request_lock();
    let wav = pcm_wav(SAMPLE_RATE as usize / 2, 0);
    let response = request(
        "POST",
        "/api/transcribe?language=en",
        &[("Content-Type", "audio/wav")],
        &wav,
    );
    assert_eq!(response.status, 200, "{}", response.body);
    assert!(response.body.contains("\"language\":\"en\""));
    assert_ne!(response.status, 401);
    assert!(response.header("www-authenticate").is_none());
}

#[test]
fn authorization_header_is_ignored() {
    let _guard = request_lock();
    let wav = pcm_wav(SAMPLE_RATE as usize / 2, 1);
    let response = request(
        "POST",
        "/api/transcribe?language=en",
        &[
            ("Content-Type", "audio/wav"),
            ("Authorization", "Bearer unused-token"),
        ],
        &wav,
    );
    assert_eq!(response.status, 200, "{}", response.body);
}

#[test]
fn get_is_method_not_allowed() {
    let _guard = request_lock();
    let response = request("GET", "/api/transcribe", &[], &[]);
    assert_eq!(response.status, 405, "{}", response.body);
    assert_eq!(response.header("allow"), Some("POST"));
}

#[test]
fn oversized_upload_is_rejected() {
    let _guard = request_lock();
    let body = vec![0_u8; 4_000_001];
    let response = request(
        "POST",
        "/api/transcribe",
        &[("Content-Type", "audio/wav")],
        &body,
    );
    assert_eq!(response.status, 413, "{}", response.body);
    assert!(response.body.contains("4,000,000"));
}

#[test]
fn unsupported_format_is_rejected() {
    let _guard = request_lock();
    let response = request(
        "POST",
        "/api/transcribe",
        &[("Content-Type", "audio/mpeg")],
        b"ID3fake-mp3",
    );
    assert_eq!(response.status, 415, "{}", response.body);
}

#[test]
fn audio_longer_than_120_seconds_is_rejected() {
    let _guard = request_lock();
    let wav = pcm_wav((SAMPLE_RATE as usize) * 121, 0);
    let response = request(
        "POST",
        "/api/transcribe",
        &[("Content-Type", "audio/wav")],
        &wav,
    );
    assert_eq!(response.status, 413, "{}", response.body);
    assert!(response.body.contains("120 seconds"));
}

#[test]
fn repeat_upload_hits_instance_cache() {
    let _guard = request_lock();
    let wav = pcm_wav(SAMPLE_RATE as usize / 2, 2);
    let first = request(
        "POST",
        "/api/transcribe?language=en",
        &[("Content-Type", "audio/wav")],
        &wav,
    );
    assert_eq!(first.status, 200, "{}", first.body);
    assert_eq!(first.header("x-tinyasr-cache"), Some("MISS"));

    let second = request(
        "POST",
        "/api/transcribe?language=en",
        &[("Content-Type", "audio/wav")],
        &wav,
    );
    assert_eq!(second.status, 200, "{}", second.body);
    assert_eq!(second.header("x-tinyasr-cache"), Some("HIT"));
    assert_eq!(first.body, second.body);
}

#[test]
fn no_store_skips_cache() {
    let _guard = request_lock();
    let wav = pcm_wav(SAMPLE_RATE as usize / 2, 3);
    let response = request(
        "POST",
        "/api/transcribe?language=en",
        &[("Content-Type", "audio/wav"), ("Cache-Control", "no-store")],
        &wav,
    );
    assert_eq!(response.status, 200, "{}", response.body);
    assert_eq!(response.header("x-tinyasr-cache"), Some("BYPASS"));
}

#[test]
fn busy_instance_returns_retry_after() {
    let _guard = request_lock();
    let warmup = pcm_wav(SAMPLE_RATE as usize / 4, 9);
    let warmed = request(
        "POST",
        "/api/transcribe?language=en",
        &[("Content-Type", "audio/wav"), ("Cache-Control", "no-store")],
        &warmup,
    );
    assert_eq!(warmed.status, 200, "{}", warmed.body);

    let first_wav = pcm_wav(SAMPLE_RATE as usize * 4, 4);
    let second_wav = pcm_wav(SAMPLE_RATE as usize / 2, 5);
    let (started_tx, started_rx) = mpsc::channel();
    let first = thread::spawn(move || {
        request_started(
            "POST",
            "/api/transcribe?language=en",
            &[("Content-Type", "audio/wav"), ("Cache-Control", "no-store")],
            &first_wav,
            Some(started_tx),
        )
    });
    started_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("first request written");
    thread::sleep(Duration::from_millis(50));

    let busy = request(
        "POST",
        "/api/transcribe?language=en",
        &[("Content-Type", "audio/wav"), ("Cache-Control", "no-store")],
        &second_wav,
    );
    let first = first.join().expect("first request");
    assert_eq!(first.status, 200, "{}", first.body);
    assert_eq!(busy.status, 429, "{}", busy.body);
    assert_eq!(busy.header("retry-after"), Some("1"));
}
