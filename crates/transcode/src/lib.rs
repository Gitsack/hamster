//! FFmpeg 7+ streaming from an already-authorized regular file. The child
//! inherits only the input descriptor, never a path or URL from a request.
use axum::{
    body::{Body, Bytes},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use std::{io, process::Stdio, time::Duration};
use tokio::{
    fs::File,
    io::AsyncReadExt,
    process::{Child, Command},
    sync::{Semaphore, mpsc},
    time::timeout,
};
use tokio_stream::wrappers::ReceiverStream;

static ENCODERS: Semaphore = Semaphore::const_new(2);
static PROBES: Semaphore = Semaphore::const_new(4);
const IDLE: Duration = Duration::from_secs(30);
const INVALID: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const UNAVAILABLE: StatusCode = StatusCode::SERVICE_UNAVAILABLE;

pub async fn subtitle_input(probe: bool, file: File) -> Result<Command, StatusCode> {
    input(if probe { "ffprobe" } else { "ffmpeg" }, file).await
}

async fn input(program: &str, file: File) -> Result<Command, StatusCode> {
    // Even fstat can block on a stalled network share.
    let metadata = timeout(IDLE, file.metadata())
        .await
        .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?;
    if !metadata.map_err(|_| INVALID)?.is_file() {
        return Err(INVALID);
    }
    let mut cmd = Command::new(program);
    // fd: keeps seeking available without granting network or filesystem
    // protocols to a nested playlist. Only allow standalone media demuxers.
    cmd.kill_on_drop(true)
        .stdin(Stdio::from(file.into_std().await))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .args([
            "-v",
            "error",
            "-max_alloc",
            "134217728",
            "-protocol_whitelist",
            "fd",
            "-format_whitelist",
            "mov,matroska,avi,asf,flv,mpeg,mpegts,ogg,mp3,flac,wav,aac,aiff,ape,wv,ac3,eac3,dts",
            "-probesize",
            "8388608",
            "-analyzeduration",
            "5000000",
        ]);
    Ok(cmd)
}

pub async fn duration(file: File) -> Result<f64, StatusCode> {
    let _slot = PROBES
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let mut cmd = input("ffprobe", file).await?;
    // Only one numeric field is emitted, regardless of attached metadata.
    let output = timeout(
        Duration::from_secs(10),
        cmd.args(["-show_entries", "format=duration", "-of", "csv=p=0", "fd:"])
            .output(),
    )
    .await
    .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
    .map_err(|_| UNAVAILABLE)?;
    if !output.status.success() {
        return Err(INVALID);
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
        .ok_or(INVALID)
}

/// The container duration and each stream's type and codec as ffprobe JSON,
/// so the player can ask the browser whether it decodes them.
pub async fn streams(file: File) -> Result<Vec<u8>, StatusCode> {
    let _slot = PROBES
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let mut cmd = input("ffprobe", file).await?;
    let output = timeout(
        Duration::from_secs(10),
        cmd.args([
            "-show_entries",
            "format=duration:stream=codec_type,codec_name",
            "-of",
            "json",
            "fd:",
        ])
        .output(),
    )
    .await
    .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
    .map_err(|_| UNAVAILABLE)?;
    if !output.status.success() || output.stdout.len() > 64 * 1024 {
        return Err(INVALID);
    }
    Ok(output.stdout)
}

#[derive(Clone, Copy, Default)]
pub enum Speed {
    Quality,
    #[default]
    Balanced,
    Fast,
}
#[derive(Clone, Copy, Default)]
pub enum Height {
    Sd,
    Hd,
    #[default]
    FullHd,
}
#[derive(Clone, Copy, Default)]
pub struct Video {
    pub speed: Speed,
    pub height: Height,
}

pub async fn stream(file: File, audio_only: bool, start: f64) -> Result<Response, StatusCode> {
    configured(file, audio_only, start, Video::default(), false).await
}

pub const SEGMENT_SECONDS: u32 = 6;
pub async fn configured(
    file: File,
    audio_only: bool,
    start: f64,
    video: Video,
    segment: bool,
) -> Result<Response, StatusCode> {
    if !start.is_finite() || !(0.0..=604800.0).contains(&start) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let slot = if segment {
        timeout(Duration::from_secs(12), ENCODERS.acquire())
            .await
            .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?
            .map_err(|_| UNAVAILABLE)?
    } else {
        ENCODERS
            .try_acquire()
            .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?
    };
    let mut cmd = input("ffmpeg", file).await?;
    cmd.args(["-nostdin", "-threads", "2", "-filter_threads", "1", "-ss"])
        .arg(format!("{start:.6}"))
        .args([
            "-i",
            "fd:",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-ac",
            "2",
        ]);
    let mime = if audio_only {
        cmd.args([
            "-map",
            "0:a:0",
            "-c:a",
            "libmp3lame",
            "-b:a",
            "192k",
            "-f",
            "mp3",
        ]);
        "audio/mpeg"
    } else {
        let preset = match video.speed {
            Speed::Quality => "fast",
            Speed::Balanced => "veryfast",
            Speed::Fast => "superfast",
        };
        let (w, h) = match video.height {
            Height::Sd => (854, 480),
            Height::Hd => (1280, 720),
            Height::FullHd => (1920, 1080),
        };
        cmd.args(["-map","0:V:0","-map","0:a:0?","-vf"])
            .arg(format!("scale=w='min({w},iw)':h='min({h},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2"))
            .args(["-c:v","libx264","-threads:v","2","-preset",preset,"-crf","22",
            "-pix_fmt","yuv420p","-g","60","-maxrate","8M","-bufsize","16M",
            "-c:a","aac","-b:a","160k"]);
        if segment {
            // Each request encodes at most one independently decodable TS segment.
            cmd.arg("-t")
                .arg(SEGMENT_SECONDS.to_string())
                .arg("-output_ts_offset")
                .arg(format!("{start:.6}"))
                .args([
                    "-bf",
                    "0",
                    "-muxdelay",
                    "0",
                    "-mpegts_flags",
                    "+initial_discontinuity",
                    "-f",
                    "mpegts",
                ]);
            "video/mp2t"
        } else {
            cmd.args([
                "-movflags",
                "+empty_moov+frag_keyframe+default_base_moof",
                "-frag_duration",
                "1000000",
                "-f",
                "mp4",
            ]);
            "video/mp4"
        }
    };
    let mut child = cmd.arg("pipe:1").spawn().map_err(|_| UNAVAILABLE)?;
    let mut stdout = child.stdout.take().ok_or(UNAVAILABLE)?;
    let mut buffer = vec![0u8; 64 * 1024];
    // Fail cleanly before sending HTTP 200 on unsupported input.
    let n = timeout(IDLE, stdout.read(&mut buffer))
        .await
        .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
        .map_err(|_| INVALID)?;
    if n == 0 {
        return Err(INVALID);
    }
    let (sender, receiver) = mpsc::channel::<io::Result<Bytes>>(4);
    tokio::spawn(async move {
        let _slot = slot;
        let mut size = n;
        loop {
            let frame = Ok(Bytes::copy_from_slice(&buffer[..size]));
            if !matches!(timeout(IDLE, sender.send(frame)).await, Ok(Ok(()))) {
                break;
            }
            tokio::select! {
                _ = sender.closed() => break,
                result = timeout(IDLE, stdout.read(&mut buffer)) => match result {
                    Ok(Ok(0)) => {
                        if !matches!(timeout(IDLE, child.wait()).await, Ok(Ok(s)) if s.success()) {
                            fail(&sender).await;
                        }
                        return;
                    }
                    Ok(Ok(count)) => size = count,
                    _ => {
                        fail(&sender).await;
                        break;
                    }
                }
            }
        }
        // Reap the child before releasing its encoder slot. kill_on_drop
        // covers cancellation during startup and task abortion.
        stop(child).await;
    });
    let body = Body::from_stream(ReceiverStream::new(receiver));
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response())
}

async fn fail(sender: &mpsc::Sender<io::Result<Bytes>>) {
    let _ = timeout(
        IDLE,
        sender.send(Err(io::Error::other("transcode interrupted"))),
    )
    .await;
}

async fn stop(mut child: Child) {
    let _ = child.kill().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use tempfile::NamedTempFile;

    #[tokio::test]
    async fn rejects_invalid_seek_before_starting_a_child() {
        for start in [-1.0, f64::NAN, f64::INFINITY, 604801.0] {
            let file = File::from_std(tempfile::tempfile().unwrap());
            assert_eq!(
                stream(file, false, start).await.unwrap_err(),
                StatusCode::BAD_REQUEST
            );
        }
    }

    #[tokio::test]
    #[ignore = "requires FFmpeg 7+ with libx264 and libmp3lame"]
    async fn ffmpeg_roundtrip() {
        let media = NamedTempFile::new().unwrap();
        let status = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=640x360:duration=8",
                "-f",
                "lavfi",
                "-i",
                "sine=duration=8",
                "-threads",
                "1",
                "-c:v",
                "mpeg4",
                "-c:a",
                "aac",
                "-f",
                "matroska",
            ])
            .arg(media.path())
            .status()
            .await
            .unwrap();
        assert!(status.success());
        let open = || File::open(media.path());
        let length = duration(open().await.unwrap()).await.unwrap();
        assert!((length - 8.0).abs() < 0.1);
        for (audio, mime, codec) in [(false, "video/mp4", "h264"), (true, "audio/mpeg", "mp3")] {
            let res = stream(open().await.unwrap(), audio, 6.0).await.unwrap();
            assert_eq!(res.headers()[header::CONTENT_TYPE], mime);
            let bytes = to_bytes(res.into_body(), 4 * 1024 * 1024).await.unwrap();
            let output = NamedTempFile::new().unwrap();
            tokio::fs::write(output.path(), bytes).await.unwrap();
            let result = Command::new("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-show_entries",
                    "stream=codec_name",
                    "-of",
                    "csv=p=0",
                ])
                .arg(output.path())
                .output()
                .await
                .unwrap();
            assert!(String::from_utf8_lossy(&result.stdout).contains(codec));
            let elapsed = duration(File::open(output.path()).await.unwrap())
                .await
                .unwrap();
            assert!((elapsed - 2.0).abs() < 0.3);
        }

        // Two slow readers fill both queues. Dropping their response bodies
        // must immediately release the encoders without waiting for the idle limit.
        let first = stream(open().await.unwrap(), false, 0.0).await.unwrap();
        let second = stream(open().await.unwrap(), false, 0.0).await.unwrap();
        assert_eq!(
            stream(open().await.unwrap(), false, 0.0).await.unwrap_err(),
            StatusCode::TOO_MANY_REQUESTS
        );
        drop((first, second));
        let slots = timeout(Duration::from_secs(3), ENCODERS.acquire_many(2))
            .await
            .unwrap()
            .unwrap();
        drop(slots);
    }
}
