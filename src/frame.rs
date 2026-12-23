use super::{Read, Result};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[cfg(target_os = "macos")]
fn native(input: &Path, output: &Path) -> Result<bool> {
    use std::{
        ffi::{CString, c_char, c_int},
        os::unix::ffi::OsStrExt,
    };
    unsafe extern "C" {
        fn pptx_frame(source: *const c_char, destination: *const c_char) -> c_int;
    }
    let source = CString::new(input.as_os_str().as_bytes())?;
    let destination = CString::new(output.as_os_str().as_bytes())?;
    // SAFETY: both strings live through the synchronous call and are not retained.
    Ok(unsafe { pptx_frame(source.as_ptr(), destination.as_ptr()) } != 0)
}

pub fn extract(mut video: impl Read, name: &str) -> Result<Vec<u8>> {
    // Seekable input is needed for MP4s with a trailing movie atom.
    let dir = tempfile::tempdir()?;
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext)
        .filter(|ext| {
            !ext.is_empty() && ext.len() <= 8 && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        .unwrap_or("mp4");
    let input = dir.path().join(format!("video.{ext}"));
    let output = dir.path().join("poster.jpg");
    std::io::copy(&mut video, &mut std::fs::File::create(&input)?)?;
    // Official packages ship a standalone LGPL executable next to both binaries.
    let bundled =
        std::env::current_exe()?.with_file_name(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX));
    if bundled.is_file() {
        ffmpeg(bundled, &input, &output)?;
        return Ok(std::fs::read(output)?);
    }
    #[cfg(target_os = "macos")]
    if native(&input, &output)? {
        return Ok(std::fs::read(output)?);
    }
    ffmpeg("ffmpeg".into(), &input, &output)?;
    Ok(std::fs::read(output)?)
}

fn ffmpeg(program: PathBuf, input: &Path, output: &Path) -> Result<()> {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let status = command
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-y",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "matroska,webm,avi,asf,mpeg,mpegts,flv,ogg,rm,h264,hevc,mov,mp4,m4a,3gp,3g2,mj2",
            "-i",
        ])
        .arg(input)
        .args([
            "-map",
            "0:V:0",
            "-frames:v",
            "1",
            "-q:v",
            "2",
            "-f",
            "image2",
        ])
        .arg(output)
        .status()
        .map_err(|e| format!("cannot extract first frame; install FFmpeg ({e})"))?;
    if !status.success() || !output.is_file() {
        return Err("FFmpeg could not decode the first video frame".into());
    }
    Ok(())
}
