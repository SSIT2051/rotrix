//! End-to-end tests for the built-in engine against a local, Range-capable
//! HTTP server. These exercise the real network path, not a mock.

use rotrix_core::native::{DownloadSpec, JobState, NativeDownload};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn payload(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

/// Minimal HTTP/1.1 server that honours `Range: bytes=a-b` with 206 responses.
async fn spawn_range_server(body: Vec<u8>, requests: Arc<AtomicU64>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let body = body.clone();
            let requests = requests.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 4096];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                requests.fetch_add(1, Ordering::Relaxed);
                let range = request.lines().find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("range: bytes=")
                        .map(str::to_string)
                });
                let (status, extra, slice) = match range {
                    Some(spec) => {
                        let mut parts = spec.split('-');
                        let start: usize = parts.next().unwrap_or("0").trim().parse().unwrap_or(0);
                        let end: usize = parts
                            .next()
                            .filter(|s| !s.trim().is_empty())
                            .and_then(|s| s.trim().parse().ok())
                            .unwrap_or(body.len() - 1)
                            .min(body.len() - 1);
                        let end = end.max(start);
                        (
                            "206 Partial Content",
                            format!(
                                "Content-Range: bytes {start}-{end}/{}\r\nAccept-Ranges: bytes\r\n",
                                body.len()
                            ),
                            body[start..=end].to_vec(),
                        )
                    }
                    None => (
                        "200 OK",
                        "Accept-Ranges: bytes\r\n".to_string(),
                        body.clone(),
                    ),
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Disposition: attachment; filename=\"payload.bin\"\r\n{extra}Connection: close\r\n\r\n",
                    slice.len()
                );
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(&slice).await;
                let _ = socket.flush().await;
            });
        }
    });
    format!("http://{addr}/payload.bin")
}

async fn wait_done(job: &NativeDownload, seconds: u64) -> rotrix_core::native::NativeSnapshot {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(seconds);
    loop {
        let snapshot = job.snapshot();
        match JobState::from_state_str(&snapshot.state) {
            JobState::Completed => return snapshot,
            JobState::Error => panic!("job failed: {:?}", snapshot.error),
            _ => {}
        }
        if tokio::time::Instant::now() > deadline {
            panic!("job did not finish: {snapshot:?}");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn spec(url: String, dir: &std::path::Path, connections: usize, min_split: u64) -> DownloadSpec {
    DownloadSpec {
        id: "job-1".into(),
        uris: vec![url],
        save_dir: dir.to_path_buf(),
        filename: None,
        connections,
        min_split_size: min_split,
        user_agent: "rotrix-test/1.0".into(),
        max_tries: 2,
        retry_wait: 0,
        global_limit: Arc::new(AtomicU64::new(0)),
    }
}

#[tokio::test]
async fn single_connection_download_writes_exact_bytes() {
    let body = payload(512 * 1024);
    let requests = Arc::new(AtomicU64::new(0));
    let url = spawn_range_server(body.clone(), requests.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let job = NativeDownload::start(spec(url, dir.path(), 1, 10 * 1024 * 1024));
    let snapshot = wait_done(&job, 15).await;
    assert_eq!(snapshot.downloaded_bytes as usize, body.len());
    assert_eq!(snapshot.filename, "payload.bin");
    let written = tokio::fs::read(dir.path().join("payload.bin"))
        .await
        .unwrap();
    assert_eq!(written, body);
    assert!(!dir.path().join("payload.bin.aria2").exists());
}

#[tokio::test]
async fn segmented_download_uses_multiple_ranges_and_is_byte_identical() {
    let body = payload(2 * 1024 * 1024);
    let requests = Arc::new(AtomicU64::new(0));
    let url = spawn_range_server(body.clone(), requests.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let job = NativeDownload::start(spec(url, dir.path(), 4, 256 * 1024));
    let snapshot = wait_done(&job, 30).await;
    assert_eq!(snapshot.downloaded_bytes as usize, body.len());
    let written = tokio::fs::read(dir.path().join("payload.bin"))
        .await
        .unwrap();
    assert_eq!(written.len(), body.len());
    assert_eq!(written, body);
    assert!(
        requests.load(Ordering::Relaxed) >= 5,
        "expected probe + one request per segment, saw {}",
        requests.load(Ordering::Relaxed)
    );
}

#[tokio::test]
async fn pause_freezes_progress_and_resume_finishes() {
    let body = payload(4 * 1024 * 1024);
    let requests = Arc::new(AtomicU64::new(0));
    let url = spawn_range_server(body.clone(), requests.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let mut job_spec = spec(url, dir.path(), 1, 10 * 1024 * 1024);
    // Throttle to 2 MiB/s so the pause window is reliable.
    job_spec.global_limit = Arc::new(AtomicU64::new(2 * 1024 * 1024));
    let job = NativeDownload::start(job_spec);
    tokio::time::sleep(Duration::from_millis(300)).await;
    job.pause();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let paused = job.snapshot();
    assert_eq!(paused.state, "paused");
    tokio::time::sleep(Duration::from_millis(400)).await;
    let later = job.snapshot();
    assert_eq!(
        later.downloaded_bytes, paused.downloaded_bytes,
        "paused job kept downloading"
    );
    job.resume();
    let done = wait_done(&job, 30).await;
    assert_eq!(done.downloaded_bytes as usize, body.len());
    let written = tokio::fs::read(dir.path().join("payload.bin"))
        .await
        .unwrap();
    assert_eq!(written, body);
}

#[tokio::test]
async fn http_error_surfaces_as_job_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = [0u8; 1024];
            let _ = socket.read(&mut buffer).await;
            let _ = socket
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let job = NativeDownload::start(spec(
        format!("http://{addr}/missing.bin"),
        dir.path(),
        1,
        1024,
    ));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if job.state() == JobState::Error {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "404 never surfaced");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let snapshot = job.snapshot();
    assert!(snapshot.error.unwrap_or_default().contains("404"));
}

/// HLS: master playlist → fMP4 media playlist with a byte-ranged init and two
/// segments. The engine must fetch each part, honour the range and concatenate
/// them in order.
#[tokio::test]
async fn hls_manifest_downloads_every_segment_in_order() {
    let init = payload(720);
    let first = payload(1024);
    let second = payload(2048);
    let media_playlist = "#EXTM3U\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-MEDIA-SEQUENCE:1\n\
#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"720@0\"\n\
#EXTINF:4.0,\nseg0.m4s\n#EXTINF:4.0,\nseg1.m4s\n#EXT-X-ENDLIST\n";
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=900000\nhi/index.m3u8\n";
    let mut init_body = init.clone();
    init_body.extend_from_slice(&first); // the range must cut this tail off
    let mut expected = init.clone();
    expected.extend_from_slice(&first);
    expected.extend_from_slice(&second);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let master = master.to_string();
            let media_playlist = media_playlist.to_string();
            let init_body = init_body.clone();
            let first = first.clone();
            let second = second.clone();
            let init_len = init.len();
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 4096];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                let path = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                let range = request.lines().find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("range: bytes=")
                        .map(str::to_string)
                });
                let (status, content_type, body) = match path.as_str() {
                    "/master.m3u8" => (
                        "200 OK",
                        "application/vnd.apple.mpegurl",
                        master.into_bytes(),
                    ),
                    "/hi/index.m3u8" => (
                        "200 OK",
                        "application/vnd.apple.mpegurl",
                        media_playlist.into_bytes(),
                    ),
                    "/hi/init.mp4" | "/hi/seg0.m4s" | "/hi/seg1.m4s" => {
                        let mut body = if path.ends_with("init.mp4") {
                            init_body.clone()
                        } else if path.ends_with("seg0.m4s") {
                            first.clone()
                        } else {
                            second.clone()
                        };
                        if path.ends_with("init.mp4") {
                            if let Some(spec) = range {
                                let start: usize =
                                    spec.split('-').next().unwrap_or("0").parse().unwrap_or(0);
                                body = init_body[start..start + init_len].to_vec();
                            } else {
                                body.truncate(init_len);
                            }
                        }
                        ("200 OK", "video/mp4", body)
                    }
                    _ => ("404 Not Found", "text/plain", Vec::new()),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
                let _ = socket.flush().await;
            });
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let url = format!("http://{addr}/master.m3u8");
    let job = NativeDownload::start(spec(url, dir.path(), 1, 10 * 1024 * 1024));
    let snapshot = wait_done(&job, 15).await;
    let written = tokio::fs::read(dir.path().join("master.ts")).await.unwrap();
    assert_eq!(written, expected);
    assert_eq!(snapshot.downloaded_bytes as usize, expected.len());
    assert!(snapshot.filename.ends_with(".ts"), "{}", snapshot.filename);
}
