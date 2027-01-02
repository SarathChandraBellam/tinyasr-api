use std::{
    convert::Infallible,
    env,
    error::Error,
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::Duration,
};

use http::{Method, StatusCode, header};
use hyper::{server::conn::http1, service::service_fn};
use hyper_util::rt::TokioIo;
use serde_json::json;
use tokio::net::TcpListener;
use vercel_runtime::{Request, Response, ResponseBody};

const DEFAULT_HOST: &str = "0.0.0.0";
const DEFAULT_PORT: u16 = 3000;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    if env::args().nth(1).as_deref() == Some("healthcheck") {
        healthcheck()?;
        return Ok(());
    }

    let addr = listen_addr()?;
    let listener = TcpListener::bind(addr).await?;
    eprintln!("tinyasr-server listening on {addr}");

    loop {
        let (stream, _) = listener.accept().await?;
        tokio::spawn(async move {
            let io = TokioIo::new(stream);
            if let Err(error) = http1::Builder::new()
                .keep_alive(true)
                .serve_connection(io, service_fn(route))
                .await
            {
                eprintln!("connection error: {error}");
            }
        });
    }
}

fn listen_addr() -> Result<SocketAddr, Box<dyn Error + Send + Sync>> {
    let host = env::var("HOST").unwrap_or_else(|_| DEFAULT_HOST.to_owned());
    let port = match env::var("PORT") {
        Ok(value) => value
            .parse()
            .map_err(|_| format!("PORT must be a u16, got {value:?}"))?,
        Err(_) => DEFAULT_PORT,
    };
    Ok(format!("{host}:{port}").parse()?)
}

async fn route(request: Request) -> Result<Response<ResponseBody>, Infallible> {
    if matches!(request.uri().path(), "/health" | "/healthz") {
        return Ok(health(request.method()));
    }
    Ok(tinyasr_api::handle(request).await)
}

fn health(method: &Method) -> Response<ResponseBody> {
    if method != Method::GET && method != Method::HEAD {
        let mut response = json_response(
            StatusCode::METHOD_NOT_ALLOWED,
            json!({ "error": "Use GET" }),
        );
        response
            .headers_mut()
            .insert(header::ALLOW, header::HeaderValue::from_static("GET, HEAD"));
        return response;
    }
    json_response(StatusCode::OK, json!({ "status": "ok" }))
}

fn json_response(status: StatusCode, value: serde_json::Value) -> Response<ResponseBody> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "no-store")
        .body(ResponseBody::from(value))
        .expect("valid response")
}

fn healthcheck() -> Result<(), Box<dyn Error + Send + Sync>> {
    let port = match env::var("PORT") {
        Ok(value) => value.parse().unwrap_or(DEFAULT_PORT),
        Err(_) => DEFAULT_PORT,
    };
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(
        format!("GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    if response.starts_with("HTTP/1.1 200") || response.starts_with("HTTP/1.0 200") {
        Ok(())
    } else {
        Err("healthcheck failed".into())
    }
}
