use super::{Duration, Profile, Uuid, Value, json};
use rustix::fs::{AtFlags, Mode, OFlags, linkat, open, openat, unlinkat};
use std::{
    fs::File,
    io::{Result as IoResult, Seek},
    os::unix::fs::MetadataExt,
    path::{Component, Path},
    process::Stdio,
};
use tokio::process::Command;

type Result<T> = std::result::Result<T, &'static str>;
pub(super) fn safe_label(label: &str) -> bool {
    !label.trim().is_empty()
        && label.trim() == label
        && label.chars().count() <= 64
        && !label
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        && !label.ends_with('.')
}

// Keep a descriptor for the original directory throughout encoding. Neither
// FFmpeg nor ffprobe accepts a filesystem path from the request or the DB.
struct Work {
    dir: File,
    source: File,
    output: File,
    tmp: String,
    name: String,
    relative: String,
}
impl Drop for Work {
    fn drop(&mut self) {
        let _ = unlinkat(&self.dir, self.tmp.as_str(), AtFlags::empty());
    }
}
fn prepare(root: &Path, path: &Path, label: &str) -> IoResult<Work> {
    let invalid = || std::io::Error::other("Invalid path");
    if !safe_label(label)
        || !root.is_absolute()
        || root.parent().is_none()
        || root.components().any(|c| c == Component::ParentDir)
    {
        return Err(invalid());
    }
    let flags = OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let read = flags | OFlags::RDONLY;
    let mut dir: File = open(root, read | OFlags::DIRECTORY, Mode::empty())?.into();
    let mut parts = path.components();
    let Some(Component::Normal(filename)) = parts.next_back() else {
        return Err(invalid());
    };
    for part in parts {
        let Component::Normal(segment) = part else {
            return Err(invalid());
        };
        dir = openat(&dir, segment, read | OFlags::DIRECTORY, Mode::empty())?.into();
    }
    let source: File = openat(&dir, filename, read, Mode::empty())?.into();
    if !source.metadata()?.is_file() {
        return Err(invalid());
    }
    let stem = path
        .file_stem()
        .and_then(|v| v.to_str())
        .ok_or_else(invalid)?;
    let name = format!("{stem} - {label}.mkv");
    let relative = path
        .with_file_name(&name)
        .to_str()
        .ok_or_else(invalid)?
        .to_owned();
    if rustix::fs::statat(&dir, name.as_str(), AtFlags::SYMLINK_NOFOLLOW).is_ok() {
        return Err(invalid());
    }
    let tmp = format!(".{}.partial", Uuid::new_v4());
    let output: File = openat(
        &dir,
        tmp.as_str(),
        flags | OFlags::CREATE | OFlags::EXCL | OFlags::RDWR,
        Mode::from_raw_mode(0o644),
    )?
    .into();
    Ok(Work {
        dir,
        source,
        output,
        tmp,
        name,
        relative,
    })
}
impl Work {
    fn publish(self) -> IoResult<(String, i64)> {
        self.output.sync_all()?;
        let meta = self.output.metadata()?;
        let tmp = rustix::fs::statat(&self.dir, self.tmp.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
        if meta.ino() != tmp.st_ino as u64 || meta.dev() != tmp.st_dev as u64 {
            return Err(std::io::Error::other("Work file changed"));
        }
        // Hard links atomically fail when a destination already exists. Never
        // fall back to rename, which can silently clobber another file.
        linkat(
            &self.dir,
            self.tmp.as_str(),
            &self.dir,
            self.name.as_str(),
            AtFlags::empty(),
        )?;
        Ok((self.relative.clone(), meta.len() as i64))
    }
}
const INPUT: &[&str] = &[
    "-v",
    "error",
    "-max_alloc",
    "134217728",
    "-protocol_whitelist",
    "fd",
    "-format_whitelist",
    "mov,matroska,avi,asf,flv,mpeg,mpegts,ogg",
];
const IO: &str = "Could not access a regular file in the movie folder.";
pub(super) async fn probe(file: &mut File) -> Result<(f64, Value)> {
    const ERR: &str = "Cannot verify video streams and duration.";
    file.rewind().map_err(|_| IO)?;
    let out = tokio::time::timeout(
        Duration::from_secs(30),
        Command::new("ffprobe")
            .kill_on_drop(true)
            .args(INPUT)
            .args([
                "-select_streams",
                "V:0",
                "-show_entries",
                "stream=width,height,codec_name,color_transfer:format=duration",
                "-of",
                "json",
                "fd:",
            ])
            .stdin(Stdio::from(file.try_clone().map_err(|_| IO)?))
            .stderr(Stdio::null())
            .output(),
    )
    .await
    .map_err(|_| ERR)?
    .map_err(|_| ERR)?;
    let info: Value = serde_json::from_slice(&out.stdout).map_err(|_| ERR)?;
    let v = &info["streams"][0];
    if !out.status.success() || !v["height"].is_number() {
        return Err(ERR);
    }
    if matches!(
        v["color_transfer"].as_str(),
        Some("smpte2084" | "arib-std-b67")
    ) {
        return Err("HDR conversion requires tone mapping.");
    }
    let duration = info["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| *v > 0.0 && v.is_finite())
        .ok_or(ERR)?;
    file.rewind().map_err(|_| IO)?;
    Ok((
        duration,
        json!({"height":v["height"],"width":v["width"],"videoCodec":v["codec_name"],"duration":duration}),
    ))
}
pub(super) async fn run(root: String, path: String, p: Profile) -> Result<(String, i64, Value)> {
    let mut work = tokio::task::spawn_blocking(move || {
        prepare(Path::new(&root), Path::new(&path), &p.label)
    })
    .await
    .map_err(|_| IO)?
    .map_err(
        |_| "Check the original, folder permissions and whether the destination already exists.",
    )?;
    let size = work.source.metadata().map_err(|_| IO)?.len();
    let (duration, _) = probe(&mut work.source).await?;
    let crf = match p.quality.as_str() {
        "high" => "19",
        "small" => "27",
        _ => "23",
    };
    let mut cmd = Command::new("ffmpeg");
    cmd.kill_on_drop(true).stdin(Stdio::from(work.source.try_clone().map_err(|_|IO)?))
        .stdout(Stdio::from(work.output.try_clone().map_err(|_|IO)?)).stderr(Stdio::null())
        .args(INPUT).args(["-nostdin","-xerror","-threads","2","-filter_threads","1","-i","fd:","-map","0:V:0","-map","0:a:0?","-vf"])
        .arg(format!("scale=w='min({},iw)':h='min({},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2",p.max_height*2,p.max_height))
        .args(["-c:v","libx264","-preset","fast","-crf",crf,"-pix_fmt","yuv420p","-threads:v","2"]);
    if p.audio == "stereo" {
        cmd.args(["-c:a", "aac", "-ac", "2", "-b:a", "160k"]);
    } else {
        cmd.args(["-c:a", "copy"]);
    }
    if p.subtitles {
        cmd.args(["-map", "0:s?", "-c:s", "copy"]);
    }
    let status = cmd
        .args(["-f", "matroska", "-fd", "1", "fd:"])
        .status()
        .await
        .map_err(|_| "FFmpeg unavailable.")?;
    if !status.success() {
        return Err("Encoding failed. Check free space and codec support.");
    }
    let bytes = work.output.metadata().map_err(|_| IO)?.len();
    if bytes == 0 || bytes >= size {
        return Err("The copy was not smaller. Try a lower resolution or smaller preset.");
    }
    let (length, info) = probe(&mut work.output).await?;
    if (duration - length).abs() > 1.0
        || info["height"].as_i64().unwrap_or_default() > p.max_height as i64
    {
        return Err("Copy did not pass duration or resolution checks.");
    }
    let (path, size) = tokio::task::spawn_blocking(move || work.publish())
        .await
        .map_err(|_| IO)?
        .map_err(
            |_| "Could not publish the copy. A new filename and hard link support are required.",
        )?;
    Ok((path, size, info))
}
